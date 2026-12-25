#![cfg_attr(all(target_os="windows", not(debug_assertions)), windows_subsystem="windows")]
mod core;
mod paged;
use paged::{Page,LARGE_DOCUMENT,MAX_PAGE_BYTES};
#[cfg(test)]
mod memory_stats;
use crate::core::*;
use eframe::egui::{self, Color32, FontId, Id, Key, Modifiers, RichText, TextEdit, ViewportCommand};
use fs2::FileExt;
use serde::{Serialize, Deserialize};
use std::{fs, path::{Path, PathBuf}, sync::mpsc, time::{Duration, Instant}};

#[derive(Serialize, Deserialize)]
struct SavedTab { path: Option<PathBuf>, draft: Option<String>, format:Format, disk_hash:Option<u64>, cursor:usize, readonly:bool }
#[derive(Serialize, Deserialize)]
struct Session { tabs:Vec<SavedTab>, active:usize, dark:bool, wrap:bool, font:f32 }
#[derive(Serialize)]
struct SavedTabRef<'a> { path:Option<&'a Path>,draft:Option<&'a str>,format:Format,disk_hash:Option<u64>,cursor:usize,readonly:bool }
#[derive(Serialize)]
struct SessionRef<'a> { tabs:Vec<SavedTabRef<'a>>,active:usize,dark:bool,wrap:bool,font:f32 }
struct Tab { id:u64, path:Option<PathBuf>, text:String, format:Format, disk_hash:Option<u64>, saved:u64, private:bool, readonly:bool, cursor:usize, dirty:bool, undo_limit:usize, scripts:u8, paged:bool, page:Option<Page> }
impl Tab {
 fn new(id:u64, private:bool)->Self {Self{id,path:None,text:String::new(),format:Format::default(),disk_hash:None,saved:fingerprint(""),private,readonly:false,cursor:0,dirty:false,undo_limit:0,scripts:0,paged:false,page:None}}
 fn name(&self)->String {self.path.as_ref().and_then(|p|p.file_name()).map(|p|p.to_string_lossy().into_owned()).unwrap_or_else(||if self.private {"Private".into()}else{"Untitled".into()})}
 fn changed(&mut self){self.dirty=fingerprint(self.text.as_str())!=self.saved;self.scripts=scripts_for(&self.text);}
 fn editor_id(&self)->Id {Id::new(("editor",self.id))}
}
struct SearchHit {path:PathBuf,line:usize,preview:String}

// Reset only this tab's widget state when changing pages/modes. Undo within
// a page remains available; cross-page operations always use the full document.
fn reset_page_widget(ctx:&egui::Context,id:Id){
    ctx.data_mut(|d|d.remove::<egui::widgets::text_edit::TextEditState>(id));
}
fn show_paged_editor(ui:&mut egui::Ui,ctx:&egui::Context,t:&mut Tab,limit:usize,font:FontId,wrap:bool,
                     select:&mut Option<(usize,usize)>,pending:&mut bool,status:&mut String){
    use egui::text::{CCursor,CCursorRange};
    let id=t.editor_id();
    let mut reset=t.page.is_none();
    let mut page=t.page.unwrap_or_else(||Page::containing(&t.text,char_to_byte(&t.text,t.cursor)));
    let mut requested=select.take();
    if let Some((a,b))=requested{
        let x=char_to_byte(&t.text,a.min(b));
        let y=char_to_byte(&t.text,a.max(b));
        if !page.contains(x,y){
            page=Page::covering(&t.text,x,y);
            reset=true;
        }
        if !page.contains(x,y){*status="Match exceeds page capacity; showing its beginning. Use full editor to select all.".into();}
    }
    let mut full=false;
    ui.horizontal(|ui|{
        ui.strong("Low-memory editor");
        if ui.add_enabled(page.start>0,egui::Button::new("Previous page")).clicked(){
            page=page.previous(&t.text);reset=true;let c=byte_to_char(&t.text,page.start);requested=Some((c,c));
        }
        if ui.add_enabled(page.end<t.text.len(),egui::Button::new("Next page")).clicked(){
            page=page.next(&t.text);reset=true;let c=byte_to_char(&t.text,page.start);requested=Some((c,c));
        }
        ui.label(format!("Bytes {}–{} of {}",page.start,page.end,t.text.len()));
        if ui.button("Full editor").on_hover_text("Edit and select across the whole file; higher RAM use. Changing mode resets Undo history.").clicked(){full=true}
    });
    ui.small("Edits, selection and Undo apply to this page. Find, Replace all and Save apply to the whole file.");
    if full{
        t.paged=false;t.page=None;t.undo_limit=0;reset_page_widget(ctx,id);
        *select=Some((t.cursor,t.cursor));ctx.request_repaint();return
    }
    if reset{
        reset_page_widget(ctx,id);
        let mut state=TextEdit::load_state(ctx,id).unwrap_or_default();
        state.set_undoer(egui::util::undoer::Undoer::with_settings(egui::util::undoer::Settings{max_undos:16,..Default::default()}));
        state.store(ctx,id);
    }
    let start_char=byte_to_char(&t.text,page.start);
    let mut value=t.text[page.start..page.end].to_owned();
    if let Some((a,b))=requested{
        let count=value.chars().count();
        let local=|c:usize|CCursor::new(c.saturating_sub(start_char).min(count));
        let mut state=TextEdit::load_state(ctx,id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(local(a),local(b))));
        state.store(ctx,id);ctx.memory_mut(|m|m.request_focus(id));
    }
    let w=ui.available_width();let h=ui.available_height().max(100.);
    // Reject oversized paste/IME batches before egui can silently truncate
    // them. The byte limit is checked again against the complete edited page.
    if ctx.memory(|m|m.has_focus(id)){
        let rejected=ctx.input_mut(|i|{
            let bytes=i.events.iter().map(|e|match e{
                egui::Event::Paste(s)|egui::Event::Text(s)|egui::Event::Ime(egui::ImeEvent::Commit(s))|egui::Event::Ime(egui::ImeEvent::Preedit(s))=>s.len(),
                _=>0
            }).fold(0usize,usize::saturating_add);
            if value.len().saturating_add(bytes)>MAX_PAGE_BYTES&&bytes>0{
                i.events.retain(|e|!matches!(e,egui::Event::Paste(_)|egui::Event::Text(_)|egui::Event::Ime(egui::ImeEvent::Commit(_))|egui::Event::Ime(egui::ImeEvent::Preedit(_))));
                true
            }else{false}
        });
        if rejected{*status="Input too large for one page. Use smaller edits or the full editor.".into();}
    }
    let char_limit=MAX_PAGE_BYTES;
    let mut layouter=|ui:&egui::Ui,s:&str,width:f32|{
        let job=egui::text::LayoutJob::simple(s.to_owned(),font.clone(),ui.visuals().text_color(),if wrap{width}else{f32::INFINITY});
        ui.fonts(|f|f.layout_job(job))
    };
    let out=egui::ScrollArea::both().id_salt(("paged-scroll",id,page.start)).auto_shrink([false,false]).show(ui,|ui|{
        let out=TextEdit::multiline(&mut value).id(id).font(font.clone()).code_editor().layouter(&mut layouter)
            .desired_width(w-12.).min_size(egui::vec2(w-12.,h)).interactive(!t.readonly).char_limit(char_limit.max(t.text[page.start..page.end].chars().count())).show(ui);
        if requested.is_some(){
            if let Some(range)=out.cursor_range{
                let rect=out.galley.pos_from_cursor(&range.primary).translate(out.galley_pos.to_vec2());
                ui.scroll_to_rect_animation(rect,Some(egui::Align::Center),egui::style::ScrollAnimation::none());
            }
        }
        out
    }).inner;
    if out.response.changed(){
        if !t.readonly&&page.replace(&mut t.text,&value,limit){
            t.changed();*pending=true;
        }else{
            *status="Edit exceeds page or document size limit; original text preserved.".into();
            reset_page_widget(ctx,id);ctx.request_repaint();t.page=Some(page);return
        }
    }
    if let Some(range)=out.state.cursor.char_range(){
        let cursor=start_char+range.primary.index.min(value.chars().count());
        if cursor!=t.cursor{t.cursor=cursor;*pending=true;}
    }
    t.page=Some(page);
}
// Use fonts installed by the OS at runtime; never redistribute system font files.
// Keep the original monospace font first, so code and Latin text are unchanged.
const TELUGU:u8=1;
const CJK:u8=2;
const DEVANAGARI:u8=4;
const TAMIL:u8=8;
const ARABIC:u8=16;
const ALL_SCRIPTS:u8=TELUGU|CJK|DEVANAGARI|TAMIL|ARABIC;
fn scripts_for(text:&str)->u8 {
    if text.is_ascii(){return 0}
    let mut mask=0;
    for c in text.chars(){
        mask|=match c as u32 {
            0x0000..=0x007F=>0,
            0x0C00..=0x0C7F=>TELUGU,
            0x3000..=0x30FF|0x31F0..=0x31FF|0x3400..=0x4DBF|0x4E00..=0x9FFF|0xF900..=0xFAFF|0xFF00..=0xFFEF|0x20000..=0x323AF=>CJK,
            0x0900..=0x097F|0xA8E0..=0xA8FF=>DEVANAGARI,
            0x0B80..=0x0BFF=>TAMIL,
            0x0600..=0x06FF|0x0750..=0x077F|0x0870..=0x08FF|0xFB50..=0xFDFF|0xFE70..=0xFEFF=>ARABIC,
            // Preserve the former fallback coverage for any unclassified Unicode.
            _=>ALL_SCRIPTS,
        };
        if mask==ALL_SCRIPTS{break}
    }
    mask
}
fn system_fallback_fonts(required:u8)->egui::FontDefinitions {
    let mut fonts=egui::FontDefinitions::default();
    #[cfg(target_os="macos")]
    let paths=[
        (TELUGU,"system-telugu", "/System/Library/Fonts/KohinoorTelugu.ttc"),
        (CJK,"system-japanese", "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc"),
        (DEVANAGARI,"system-devanagari", "/System/Library/Fonts/Supplemental/Devanagari Sangam MN.ttc"),
        (TAMIL,"system-tamil", "/System/Library/Fonts/Supplemental/Tamil Sangam MN.ttc"),
        (ARABIC,"system-arabic", "/System/Library/Fonts/GeezaPro.ttc"),
    ];
    #[cfg(target_os="windows")]
    let paths=[(TELUGU|DEVANAGARI|TAMIL,"system-indic", "Nirmala.ttf"),(CJK,"system-japanese", "YuGothR.ttc"),(ARABIC,"system-arabic", "arial.ttf")];
    #[cfg(target_os="linux")]
    let paths=[
        (TELUGU,"system-telugu", "/usr/share/fonts/truetype/noto/NotoSansTelugu-Regular.ttf"),
        (CJK,"system-japanese", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
        (DEVANAGARI,"system-devanagari", "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf"),
        (TAMIL,"system-tamil", "/usr/share/fonts/truetype/noto/NotoSansTamil-Regular.ttf"),
        (ARABIC,"system-arabic", "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf"),
    ];
    #[cfg(not(any(target_os="macos",target_os="windows",target_os="linux")))]
    let paths:[(u8,&str,&str);0]=[];
    for (mask,name, path) in paths {
        if required&mask==0{continue}
        #[cfg(target_os="windows")]
        let path=std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(||PathBuf::from("C:\\Windows")).join("Fonts").join(path);
        if let Ok(bytes)=fs::read(path) {
            fonts.font_data.insert(name.into(),egui::FontData::from_owned(bytes).into());
            for family in [egui::FontFamily::Monospace,egui::FontFamily::Proportional] {
                fonts.families.entry(family).or_default().push(name.into());
            }
        }
    }
    fonts
}
struct Editor { tabs:Vec<Tab>, active:usize, serial:u64, dark:bool, wrap:bool, font:f32, data_dir:Option<PathBuf>, _lock:Option<fs::File>, checkpoint:Instant, pending:bool, status:String, close_tab:Option<usize>, quit_prompt:bool, allow_quit:bool, find:bool, query:String,replacement:String,regex:bool,match_case:bool,whole:bool,focus_search:bool, select:Option<(usize,usize)>, goto:bool,line_number:String, folder:Option<PathBuf>, files:Vec<PathBuf>, sidebar:bool, folder_query:String, hits:Vec<SearchHit>, search_rx:Option<mpsc::Receiver<Vec<SearchHit>>>, folder_find:bool, closed_editors:Vec<Id>, font_mask:u8, ime_scripts:u8 }
impl Editor {
 fn refresh_fonts(&mut self,ctx:&egui::Context,input_scripts:u8){
    let mut required=input_scripts|self.ime_scripts;
    for tab in &self.tabs {
        required|=tab.scripts;
        if let Some(path)=&tab.path{required|=scripts_for(&path.to_string_lossy())}
    }
    if self.find{required|=scripts_for(&self.query)|scripts_for(&self.replacement)}
    if self.sidebar{
        if let Some(root)=&self.folder{required|=scripts_for(&root.to_string_lossy())}
        for path in &self.files{required|=scripts_for(&path.to_string_lossy());if required==ALL_SCRIPTS{break}}
    }
    if self.folder_find{
        required|=scripts_for(&self.folder_query);
        for hit in &self.hits{required|=scripts_for(&hit.path.to_string_lossy())|scripts_for(&hit.preview);if required==ALL_SCRIPTS{break}}
    }
    if required!=self.font_mask{
        ctx.set_fonts(system_fallback_fonts(required));
        self.font_mask=required;
        ctx.request_repaint();
    }
 }
 fn blank()->Self {
  Self{tabs:vec![Tab::new(1,false)],active:0,serial:2,dark:false,wrap:false,font:15.,data_dir:None,_lock:None,checkpoint:Instant::now(),pending:false,status:"Ready".into(),close_tab:None,quit_prompt:false,allow_quit:false,find:false,query:String::new(),replacement:String::new(),regex:false,match_case:false,whole:false,focus_search:false,select:None,goto:false,line_number:String::new(),folder:None,files:vec![],sidebar:false,folder_query:String::new(),hits:vec![],search_rx:None,folder_find:false,closed_editors:vec![],font_mask:0,ime_scripts:0}
 }
 fn new(cc:&eframe::CreationContext<'_>)->Self {
  let mut app=Self::blank();
  if let Some(dirs)=directories::ProjectDirs::from("org","HexLeaf","HexLeaf Rust") {
    let dir=dirs.data_local_dir().to_path_buf();
    let lock=fs::create_dir_all(&dir).and_then(|_|fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(dir.join("session.lock"))).and_then(|f|{FileExt::try_lock_exclusive(&f)?;Ok(f)});
    match lock {Ok(f)=>{app._lock=Some(f);app.data_dir=Some(dir.clone());app.restore(&dir);},Err(e)=>app.status=format!("Recovery unavailable: {e}. Save tabs explicitly.")}
  }
  for arg in std::env::args_os().skip(1) { let path=PathBuf::from(arg); if path.is_file(){app.open(path)} } app.theme(&cc.egui_ctx); app.refresh_fonts(&cc.egui_ctx,0); app
 }
 fn theme(&self,ctx:&egui::Context){let mut v=if self.dark{egui::Visuals::dark()}else{egui::Visuals::light()};v.selection.bg_fill=if self.dark{Color32::from_rgb(32,90,91)}else{Color32::from_rgb(193,228,221)};ctx.set_visuals(v);}
 fn restore(&mut self,dir:&Path){let path=dir.join("session.json");if !path.exists(){return} let result=fs::File::open(&path).and_then(|f|{if f.metadata()?.len()>MAX_WORKSPACE as u64*6{return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,"Session too large"))}serde_json::from_reader::<_,Session>(f).map_err(std::io::Error::other)}); match result {Ok(s)=>{self.dark=s.dark;self.wrap=s.wrap;self.font=s.font.clamp(10.,28.);let mut restored=Vec::new();let mut total=0;for st in s.tabs.into_iter().take(100){let fresh=st.path.as_ref().and_then(|p|read_bounded(p).ok()).and_then(|b|Format::decode(&b).ok().map(|(t,f)|(t,f,fingerprint(&b))));let dirty=st.draft.is_some();let (text,format,disk_hash)=if let Some(draft)=st.draft{(draft,st.format,st.disk_hash)}else if let Some(f)=fresh{(f.0,f.1,Some(f.2))}else{continue};if text.len()>MAX_FILE||total+text.len()>MAX_WORKSPACE{self.status="Some recovery tabs exceeded memory limits. Recovery disabled to preserve the original session.".into();self.data_dir=None;continue}total+=text.len();let saved=if dirty{0}else{fingerprint(text.as_str())};restored.push(Tab{id:self.serial,path:st.path,scripts:scripts_for(&text),paged:text.len()>=LARGE_DOCUMENT,page:None,text,format,disk_hash,saved,private:false,readonly:st.readonly,cursor:st.cursor,dirty,undo_limit:0});self.serial+=1;}if !restored.is_empty(){self.tabs=restored;self.active=s.active.min(self.tabs.len()-1);let p=self.tabs[self.active].cursor;self.select=Some((p,p));}},Err(e)=>{self.status=format!("Session could not be loaded and will not be overwritten: {e}");self.data_dir=None;}}}
 fn checkpoint(&mut self)->Result<(),String>{let Some(dir)=&self.data_dir else{return Err("Recovery disabled".into())};let active=self.tabs[..=self.active].iter().filter(|t|!t.private&&(t.path.is_some()||t.dirty)).count().saturating_sub(1);let tabs=self.tabs.iter().filter(|t|!t.private && (t.path.is_some()||t.dirty)).map(|t|SavedTabRef{path:t.path.as_deref(),draft:t.dirty.then_some(t.text.as_str()),format:t.format,disk_hash:t.disk_hash,cursor:t.cursor,readonly:t.readonly}).collect();let session=SessionRef{tabs,active,dark:self.dark,wrap:self.wrap,font:self.font};atomic_write_with(&dir.join("session.json"),|file|{let mut writer=std::io::BufWriter::new(file);serde_json::to_writer(&mut writer,&session).map_err(std::io::Error::other)?;std::io::Write::flush(&mut writer)}).map_err(|e|e.to_string())?;self.pending=false;self.checkpoint=Instant::now();Ok(())}
 fn new_tab(&mut self,private:bool){if self.tabs.len()>=100{self.status="Maximum 100 tabs".into();return}self.tabs.push(Tab::new(self.serial,private));self.serial+=1;self.active=self.tabs.len()-1;self.pending=true;self.select=Some((0,0));}
 fn open_dialog(&mut self){if let Some(paths)=rfd::FileDialog::new().pick_files(){for p in paths{self.open(p)}}}
 fn open(&mut self,path:PathBuf){let path=fs::canonicalize(&path).unwrap_or(path);if let Some(i)=self.tabs.iter().position(|t|t.path.as_ref()==Some(&path)&&!t.private){self.active=i;return}if self.tabs.len()>=100{self.status="Maximum 100 tabs".into();return}match read_bounded(&path).and_then(|b|{let (text,format)=Format::decode(&b)?;Ok((text,format,fingerprint(&b)))}){Ok((text,format,h))=>{if self.tabs.iter().map(|t|t.text.len()).sum::<usize>()+text.len()>MAX_WORKSPACE{self.status="Workspace limit reached; close tabs first".into();return}let saved=fingerprint(text.as_str());self.tabs.push(Tab{id:self.serial,path:Some(path),scripts:scripts_for(&text),paged:text.len()>=LARGE_DOCUMENT,page:None,text,format,disk_hash:Some(h),saved,private:false,readonly:false,cursor:0,dirty:false,undo_limit:0});self.serial+=1;self.active=self.tabs.len()-1;self.pending=true;self.select=Some((0,0));self.status="Opened file".into()},Err(e)=>self.status=e}}
 fn save(&mut self,i:usize,as_new:bool)->bool {let tab=&mut self.tabs[i];if tab.readonly{self.status="Tab is read-only".into();return false}let choose=as_new||tab.path.is_none();let path=if choose {let Some(p)=rfd::FileDialog::new().set_file_name(tab.name()).save_file() else{return false};p}else{tab.path.clone().unwrap()};self.save_to(i,path,choose) }
 fn save_to(&mut self,i:usize,path:PathBuf,choose:bool)->bool {let tab=&mut self.tabs[i];if tab.readonly{self.status="Tab is read-only".into();return false}if !choose {match read_bounded(&path){Ok(b) if Some(fingerprint(&b))==tab.disk_hash=>{},_=>{self.status="File changed on disk or is missing. Use Save As to preserve your edits.".into();return false}}}if tab.text.contains('\0'){self.status="Text contains a NUL character and cannot be safely reopened".into();return false}let bytes=tab.format.encode(&tab.text);if bytes.len()>MAX_FILE{self.status="Encoded document exceeds 8 MiB; reduce its size before saving".into();return false}match atomic_write(&path,&bytes){Ok(())=>{tab.path=Some(fs::canonicalize(&path).unwrap_or(path));tab.saved=fingerprint(tab.text.as_str());tab.disk_hash=Some(fingerprint(&bytes));tab.dirty=false;self.pending=true;self.status="Saved".into();true},Err(e)=>{self.status=format!("Save failed: {e}");false}}}
 fn save_all(&mut self){for i in 0..self.tabs.len(){if self.tabs[i].dirty&&!self.tabs[i].readonly&&!self.save(i,false){break}}}
 fn request_close(&mut self,i:usize){if self.close_tab.is_some()||self.quit_prompt{return}if self.tabs[i].dirty{self.close_tab=Some(i)}else{self.remove(i)}}
 fn remove(&mut self,i:usize){self.closed_editors.push(self.tabs[i].editor_id());self.tabs.remove(i);if self.tabs.is_empty(){self.tabs.push(Tab::new(self.serial,false));self.serial+=1;}self.active=if self.active>i{self.active-1}else{self.active.min(self.tabs.len()-1)};self.close_tab=None;self.pending=true;self.select=None;}
 fn request_quit(&mut self,ctx:&egui::Context){let needs=self.tabs.iter().any(|t|t.dirty&&(t.private||self.data_dir.is_none()));if needs{self.quit_prompt=true;return}if self.data_dir.is_some(){if let Err(e)=self.checkpoint(){self.status=format!("Recovery write failed: {e}");self.quit_prompt=true;return}}self.allow_quit=true;ctx.send_viewport_cmd(ViewportCommand::Close);}
 fn find_next(&mut self,reverse:bool){let re=match search_regex(&self.query,self.regex,self.match_case,self.whole){Ok(r)=>r,Err(e)=>{self.status=e;return}};let t=&self.tabs[self.active];let byte=char_to_byte(&t.text,t.cursor);let found=if reverse{re.find_iter(&t.text).take_while(|m|m.start()<byte).last().or_else(||re.find_iter(&t.text).last())}else{re.find_at(&t.text,byte).or_else(||re.find(&t.text))};if let Some(m)=found{self.select=Some((byte_to_char(&t.text,m.start()),byte_to_char(&t.text,m.end())));self.status="Match selected".into()}else{self.status="No matches".into()}}
 fn replace(&mut self){if self.tabs[self.active].readonly{return}let result=search_regex(&self.query,self.regex,self.match_case,self.whole).and_then(|r|replace_all(&r,&self.tabs[self.active].text,&self.replacement,self.regex));match result{Ok((text,n))=>{self.set_text(text);self.status=format!("Replaced {n} matches")},Err(e)=>self.status=e}}
 fn set_text(&mut self,text:String){if self.tabs[self.active].readonly{return}let others=self.tabs.iter().enumerate().filter(|(i,_)|*i!=self.active).map(|(_,t)|t.text.len()).sum::<usize>();if text.len()>MAX_FILE||others+text.len()>MAX_WORKSPACE{self.status="Edit exceeds workspace limits".into();return}self.tabs[self.active].text=text;self.tabs[self.active].page=None;self.tabs[self.active].changed();self.pending=true;}
 fn folder(&mut self){if let Some(path)=rfd::FileDialog::new().pick_folder(){self.files=walkdir::WalkDir::new(&path).max_depth(12).into_iter().filter_entry(|e|e.depth()==0||!e.file_name().to_string_lossy().starts_with('.')).filter_map(Result::ok).filter(|e|e.file_type().is_file()).take(5000).map(|e|e.into_path()).collect();self.files.sort();self.folder=Some(path);self.sidebar=true;}}
 fn folder_search(&mut self){let Some(root)=self.folder.clone()else{self.status="Open a folder first".into();return};let re=match search_regex(&self.folder_query,self.regex,self.match_case,self.whole){Ok(r)=>r,Err(e)=>{self.status=e;return}};let(tx,rx)=mpsc::channel();self.search_rx=Some(rx);self.hits.clear();std::thread::spawn(move||{let mut hits=Vec::new();for entry in walkdir::WalkDir::new(root).max_depth(12).into_iter().filter_entry(|e|e.depth()==0||!e.file_name().to_string_lossy().starts_with('.')).filter_map(Result::ok).filter(|e|e.file_type().is_file()).take(5000){if let Ok(bytes)=read_bounded(entry.path()){if let Ok((text,_))=Format::decode(&bytes){for (i,line) in text.lines().enumerate(){if re.is_match(line){hits.push(SearchHit{path:entry.path().into(),line:i+1,preview:line.chars().take(160).collect()});if hits.len()>=1000{break}}}}}if hits.len()>=1000{break}}let _=tx.send(hits);});}
 fn goto_line(&mut self,line:usize){let t=&self.tabs[self.active];let offset=t.text.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum::<usize>();let c=byte_to_char(&t.text,offset);self.select=Some((c,c));}
 fn shortcuts(&mut self,ctx:&egui::Context){if self.close_tab.is_some()||self.quit_prompt{return}let command=Modifiers::COMMAND;let shift=Modifiers::COMMAND|Modifiers::SHIFT;let pressed=|m,k|ctx.input_mut(|i|i.consume_key(m,k));if pressed(shift,Key::N){self.new_tab(true)}else if pressed(command,Key::N){self.new_tab(false)}if pressed(command,Key::O){self.open_dialog()}if pressed(shift,Key::S){self.save(self.active,true);}else if pressed(command,Key::S){self.save(self.active,false);}if pressed(command,Key::W){self.request_close(self.active)}if pressed(shift,Key::F){self.folder_find=true}else if pressed(command,Key::F){self.find=true;self.focus_search=true}if pressed(command,Key::G){self.find_next(false)}if pressed(command,Key::L){self.goto=true;self.line_number.clear()}if pressed(command,Key::Q){self.request_quit(ctx)}}
}
impl Editor {
 fn draw(&mut self,ctx:&egui::Context){
  let input_scripts=ctx.input(|i|{
      let mut mask=0;
      for event in &i.events{
          match event{
              egui::Event::Text(s)|egui::Event::Paste(s)=>mask|=scripts_for(s),
              egui::Event::Ime(egui::ImeEvent::Preedit(s))=>self.ime_scripts=scripts_for(s),
              egui::Event::Ime(egui::ImeEvent::Commit(s))=>{mask|=scripts_for(s);self.ime_scripts=0;},
              egui::Event::Ime(egui::ImeEvent::Disabled)=>self.ime_scripts=0,
              _=>{}
          }
      }
      mask
  });
  if ctx.input(|i|i.viewport().close_requested())&&!self.allow_quit{ctx.send_viewport_cmd(ViewportCommand::CancelClose);self.request_quit(ctx)}
  self.shortcuts(ctx);
  let dropped=ctx.input(|i|i.raw.dropped_files.iter().filter_map(|f|f.path.clone()).collect::<Vec<_>>());for p in dropped{if p.is_file(){self.open(p)}}
  if let Some(rx)=&self.search_rx{if let Ok(hits)=rx.try_recv(){self.hits=hits;self.search_rx=None;self.status=format!("{} matching lines (disk files)",self.hits.len());}else{ctx.request_repaint_after(Duration::from_millis(100));}}
  egui::TopBottomPanel::top("header").show(ctx,|ui|{
   ui.horizontal(|ui|{ui.heading(RichText::new("HexLeaf").color(if self.dark{Color32::from_rgb(116,211,173)}else{Color32::from_rgb(16,111,86)}).strong());ui.separator();
    ui.menu_button("File",|ui|{if ui.button("New tab").clicked(){self.new_tab(false);ui.close_menu()}if ui.button("New private tab").clicked(){self.new_tab(true);ui.close_menu()}if ui.button("Open files…").clicked(){self.open_dialog();ui.close_menu()}if ui.button("Open folder…").clicked(){self.folder();ui.close_menu()}if ui.button("Save").clicked(){self.save(self.active,false);ui.close_menu()}if ui.button("Save As…").clicked(){self.save(self.active,true);ui.close_menu()}if ui.button("Save all").clicked(){self.save_all();ui.close_menu()}if ui.button("Close tab").clicked(){self.request_close(self.active);ui.close_menu()}if ui.button("Quit").clicked(){self.request_quit(ctx);ui.close_menu()}});
    ui.menu_button("Edit",|ui|{if ui.button("Find / replace").clicked(){self.find=true;self.focus_search=true;ui.close_menu()}if ui.button("Go to line…").clicked(){self.goto=true;ui.close_menu()}if ui.button("Find in folder…").clicked(){self.folder_find=true;ui.close_menu()}if ui.button("Remove duplicate lines").clicked(){let t=dedupe(&self.tabs[self.active].text);self.set_text(t);ui.close_menu()}if ui.button("Sort lines").clicked(){let mut lines:Vec<_>=self.tabs[self.active].text.lines().collect();lines.sort_unstable();let text=lines.join("\n");self.set_text(text);ui.close_menu()}if ui.button("Trim trailing whitespace").clicked(){let text=self.tabs[self.active].text.split('\n').map(str::trim_end).collect::<Vec<_>>().join("\n");self.set_text(text);ui.close_menu()}if ui.button("Validate JSON").clicked(){match serde_json::from_str::<serde_json::Value>(&self.tabs[self.active].text){Ok(_)=>self.status="Valid JSON".into(),Err(e)=>self.status=e.to_string()}ui.close_menu()}});
    ui.menu_button("View",|ui|{if ui.checkbox(&mut self.dark,"Dark mode").changed(){self.theme(ctx);self.pending=true}if ui.checkbox(&mut self.wrap,"Word wrap").changed(){self.pending=true}ui.checkbox(&mut self.sidebar,"Folder sidebar");if ui.checkbox(&mut self.tabs[self.active].readonly,"Read only").changed(){self.pending=true}if ui.add(egui::Slider::new(&mut self.font,10.0..=28.0).text("Font")).changed(){self.pending=true}});
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.small("LOCAL EDITOR");});
   });
   ui.separator();ui.horizontal(|ui|{if ui.button("+ New").clicked(){self.new_tab(false)}if ui.button("Open…").clicked(){self.open_dialog()}if ui.button("Save").clicked(){self.save(self.active,false);}if ui.button("Folder").clicked(){self.folder()}ui.separator();if ui.button("Find").clicked(){self.find=!self.find;self.focus_search=self.find}if ui.button("Go to line").clicked(){self.goto=true}if ui.button(if self.dark{"Light"}else{"Dark"}).clicked(){self.dark=!self.dark;self.theme(ctx);self.pending=true}});
   ui.separator();egui::ScrollArea::horizontal().id_salt("tabs").show(ui,|ui|{ui.horizontal(|ui|{let mut choice=None;let mut close=None;for(i,t)in self.tabs.iter().enumerate(){let label=format!("{}{}{}",if t.private{"Private: "}else{""},t.name(),if t.dirty{" •"}else{""});ui.group(|ui|{if ui.selectable_label(i==self.active,label).on_hover_text(t.path.as_ref().map(|p|p.display().to_string()).unwrap_or_default()).clicked(){choice=Some(i)}if ui.small_button("×").clicked(){close=Some(i)}});}if let Some(i)=choice{self.active=i;self.pending=true;self.select=None}if let Some(i)=close{self.request_close(i)}if ui.small_button("+").clicked(){self.new_tab(false)}})});
   if self.find{ui.separator();ui.horizontal(|ui|{ui.label("Find");let r=ui.add(TextEdit::singleline(&mut self.query).desired_width(220.));if self.focus_search{r.request_focus();self.focus_search=false}if ui.button("Next").clicked()||(r.lost_focus()&&ui.input_mut(|i|i.consume_key(Modifiers::NONE,Key::Enter))){self.find_next(false)}if ui.button("Previous").clicked(){self.find_next(true)}ui.checkbox(&mut self.match_case,"Case");ui.checkbox(&mut self.whole,"Word");ui.checkbox(&mut self.regex,"Regex");if ui.button("×").clicked(){self.find=false}});ui.horizontal(|ui|{ui.label("Replace");ui.add(TextEdit::singleline(&mut self.replacement).desired_width(220.));if ui.button("Replace all").clicked(){self.replace()}});}
  });
  if self.sidebar{egui::SidePanel::left("workspace").default_width(220.).resizable(true).show(ctx,|ui|{ui.horizontal(|ui|{ui.strong("Workspace");if ui.small_button("×").clicked(){self.sidebar=false}});if let Some(root)=&self.folder{ui.label(RichText::new(root.file_name().unwrap_or_default().to_string_lossy()).strong());ui.separator();let mut path=None;egui::ScrollArea::vertical().show_rows(ui,22.,self.files.len(),|ui,range|{for i in range{let p=&self.files[i];let name=p.strip_prefix(root).unwrap_or(p).display().to_string();if ui.selectable_label(false,name).clicked(){path=Some(p.clone())}}});if let Some(p)=path{self.open(p)}}else if ui.button("Open folder…").clicked(){self.folder()}});}
  egui::TopBottomPanel::bottom("status").show(ctx,|ui|{let t=&self.tabs[self.active];let b=char_to_byte(&t.text,t.cursor);let before=&t.text[..b];let line=before.bytes().filter(|b|*b==b'\n').count()+1;let col=before.rsplit('\n').next().unwrap_or("").chars().count()+1;ui.horizontal(|ui|{ui.small(&self.status);ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.small(t.format.label());ui.separator();ui.small(format!("Ln {line}, Col {col}"));ui.separator();ui.small(format!("{} bytes",t.text.len()));if t.private{ui.label("Private");}if t.readonly{ui.label("Read only");}});});});
  egui::CentralPanel::default().show(ctx,|ui|{
   let i=self.active;let id=self.tabs[i].editor_id();let max_chars=MAX_FILE.min(MAX_WORKSPACE.saturating_sub(self.tabs.iter().enumerate().filter(|(n,_)|*n!=i).map(|(_,t)|t.text.len()).sum()));let t=&mut self.tabs[i];
   if t.paged{
       show_paged_editor(ui,ctx,t,max_chars,FontId::monospace(self.font),self.wrap,&mut self.select,&mut self.pending,&mut self.status);
       return
   }
   if t.text.len()>=LARGE_DOCUMENT&&ui.button("Switch to low-memory editor").on_hover_text("Edit bounded pages; mode change resets Undo history.").clicked(){
       t.paged=true;t.page=None;t.undo_limit=0;reset_page_widget(ctx,id);self.select=Some((t.cursor,t.cursor));ctx.request_repaint();return
   }
   let undo_limit=(1024*1024/t.text.len().max(1)).clamp(2,32);
   if t.undo_limit==0||undo_limit<t.undo_limit {let mut state=TextEdit::load_state(ctx,id).unwrap_or_default();let settings=egui::util::undoer::Settings{max_undos:undo_limit,..Default::default()};state.set_undoer(egui::util::undoer::Undoer::with_settings(settings));state.store(ctx,id);t.undo_limit=undo_limit;}
   if let Some((a,b))=self.select.take(){use egui::text::{CCursor,CCursorRange};let mut state=TextEdit::load_state(ctx,id).unwrap_or_default();let len=t.text.chars().count();state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a.min(len)),CCursor::new(b.min(len)))));state.store(ctx,id);ctx.memory_mut(|m|m.request_focus(id));}
   let height=ui.available_height().max(100.);let w=ui.available_width();let font=FontId::monospace(self.font);let wrap=self.wrap;let readonly=t.readonly;let dark=self.dark;let code=t.path.as_ref().and_then(|p|p.extension()).and_then(|e|e.to_str()).is_some_and(|e|matches!(e.to_ascii_lowercase().as_str(),"rs"|"swift"|"sql"|"xml"|"html"|"js"|"ts"|"json"|"py"|"java"|"c"|"cpp"|"css"|"sh"|"yaml"|"yml"));
   let mut layouter=|ui:&egui::Ui,string:&str,width:f32|{let mut job=highlight(string,font.clone(),ui.visuals().text_color(),dark,code);job.wrap.max_width=if wrap{width}else{f32::INFINITY};ui.fonts(|f|f.layout_job(job))};
   let out=egui::ScrollArea::both().id_salt(("scroll",t.id)).auto_shrink([false,false]).show(ui,|ui|{TextEdit::multiline(&mut t.text).id(id).font(font.clone()).code_editor().layouter(&mut layouter).desired_width(w-12.).min_size(egui::vec2(w-12.,height)).interactive(!readonly).char_limit(max_chars/4).show(ui)}).inner;
   if let Some(range)=out.state.cursor.char_range(){let new=range.primary.index;if new!=t.cursor{t.cursor=new;self.pending=true;}}
   if out.response.changed(){t.changed();self.pending=true;if t.text.len()>MAX_FILE{self.status="Document over 8 MiB; reduce its size before continuing".into()}}
  });
  if let Some(i)=self.close_tab{let title=format!("Save changes to {}?",self.tabs[i].name());egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER,[0.,0.]).show(ctx,|ui|{ui.label("Unsaved edits will be lost if discarded.");ui.horizontal(|ui|{if ui.button("Save").clicked()&&self.save(i,false){self.remove(i)}if ui.button("Discard").clicked(){self.remove(i)}if ui.button("Cancel").clicked(){self.close_tab=None}});});}
  if self.quit_prompt{egui::Window::new("Unsaved changes").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER,[0.,0.]).show(ctx,|ui|{ui.label("Some edits cannot be recovered automatically. Save them before quitting.");ui.horizontal(|ui|{if ui.button("Save all and quit").clicked(){self.save_all();if !self.tabs.iter().any(|t|t.dirty){self.quit_prompt=false;self.request_quit(ctx)}}if ui.button("Quit without saving").clicked(){self.allow_quit=true;ctx.send_viewport_cmd(ViewportCommand::Close)}if ui.button("Cancel").clicked(){self.quit_prompt=false}});});}
  if self.goto{let mut open=true;egui::Window::new("Go to line").open(&mut open).collapsible(false).show(ctx,|ui|{let r=ui.text_edit_singleline(&mut self.line_number);if ui.button("Go").clicked()||(r.lost_focus()&&ui.input_mut(|i|i.consume_key(Modifiers::NONE,Key::Enter))){if let Ok(n)=self.line_number.parse(){self.goto_line(n);self.goto=false}else{self.status="Enter a line number".into()}}});if !open{self.goto=false}}
  if self.folder_find{let mut open=true;egui::Window::new("Find in folder").open(&mut open).default_width(650.).show(ctx,|ui|{ui.horizontal(|ui|{ui.text_edit_singleline(&mut self.folder_query);if ui.add_enabled(self.search_rx.is_none(),egui::Button::new("Search")).clicked(){self.folder_search()}if self.search_rx.is_some(){ui.spinner();}});ui.small("Searches saved files in the selected folder, up to 1,000 matching lines.");let mut jump=None;egui::ScrollArea::vertical().max_height(350.).show_rows(ui,42.,self.hits.len(),|ui,range|{for i in range{let h=&self.hits[i];if ui.selectable_label(false,format!("{}:{}\n{}",h.path.display(),h.line,h.preview)).clicked(){jump=Some((h.path.clone(),h.line));}}});if let Some((path,line))=jump{self.open(path.clone());if self.tabs[self.active].path.as_ref().is_some_and(|p|*p==fs::canonicalize(&path).unwrap_or(path)){self.goto_line(line);self.folder_find=false}}});if !open{self.folder_find=false}}
  for id in self.closed_editors.drain(..){ctx.data_mut(|d|d.remove::<egui::widgets::text_edit::TextEditState>(id));}
  self.refresh_fonts(ctx,input_scripts);
  if self.pending&&self.data_dir.is_some(){if self.checkpoint.elapsed()>=Duration::from_secs(2){if let Err(e)=self.checkpoint(){self.status=format!("Recovery failed: {e}");self.checkpoint=Instant::now();}}ctx.request_repaint_after(Duration::from_secs(2));}
 }
}
impl eframe::App for Editor {fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame){self.draw(ctx)}}
fn main()->eframe::Result<()> {
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a|a=="--self-test") {
        let Some(report)=args.get(1) else{std::process::exit(2)};
        if let Err(e)=package_self_test(Path::new(report)){eprintln!("Self-test failed: {e}");std::process::exit(1)}
        return Ok(())
    }
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1100.,740.]).with_min_inner_size([640.,360.]).with_title("HexLeaf"),..Default::default()};eframe::run_native("HexLeaf",options,Box::new(|cc|Ok(Box::new(Editor::new(cc)))))}

// Lightweight lexical highlighting. Disabled for large documents, with no parser or language server running in the background.
fn highlight(text:&str,font:FontId,normal:Color32,dark:bool,code:bool)->egui::text::LayoutJob {
    use std::sync::OnceLock;
    use egui::text::TextFormat;
    static TOKENS: OnceLock<regex::Regex> = OnceLock::new();
    if !code || text.len()>128*1024 {return egui::text::LayoutJob::simple(text.to_owned(),font,normal,f32::INFINITY)}
    let tokens=TOKENS.get_or_init(||regex::Regex::new(r#"(?im)(?P<comment>//[^\n]*|--[^\n]*|\#[^\n]*)|(?P<string>"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')|(?P<number>\b\d+(?:\.\d+)?\b)|(?P<keyword>\b(?:select|from|where|join|left|right|inner|outer|group|order|by|having|union|insert|update|delete|create|table|as|and|or|not|null|distinct|case|when|then|end|begin|commit|rollback|fn|let|const|var|struct|enum|impl|pub|use|mod|class|def|return|for|while|if|else|import|true|false|match|async|await|try|catch)\b)"#).expect("static highlight pattern"));
    let mut job=egui::text::LayoutJob::default();let mut offset=0;
    let style=|color|TextFormat{font_id:font.clone(),color,..Default::default()};
    for capture in tokens.captures_iter(text) {
        let m=capture.get(0).unwrap();job.append(&text[offset..m.start()],0.,style(normal));
        let color=if capture.name("comment").is_some(){if dark{Color32::from_rgb(126,152,141)}else{Color32::from_rgb(100,117,108)}}else if capture.name("string").is_some(){if dark{Color32::from_rgb(166,218,149)}else{Color32::from_rgb(27,111,69)}}else if capture.name("number").is_some(){if dark{Color32::from_rgb(238,191,119)}else{Color32::from_rgb(161,80,12)}}else{if dark{Color32::from_rgb(157,191,252)}else{Color32::from_rgb(43,79,162)}};
        job.append(m.as_str(),0.,style(color));offset=m.end();
    }
    job.append(&text[offset..],0.,style(normal));job
}


#[cfg(test)]
mod editor_regression_tests {
    use super::*;

    #[test]
    fn tabs_have_unique_ids_and_always_keep_one_tab() {
        let mut app=Editor::blank();
        app.new_tab(false);
        app.new_tab(true);
        assert_ne!(app.tabs[0].id,app.tabs[1].id);
        assert!(app.tabs[2].private);
        app.remove(2); app.remove(1); app.remove(0);
        assert_eq!(app.tabs.len(),1);
        assert_eq!(app.active,0);
        assert!(!app.tabs[0].private);
    }

    #[test]
    fn tab_limit_is_enforced() {
        let mut app=Editor::blank();
        for _ in 0..110 {app.new_tab(false);}
        assert_eq!(app.tabs.len(),100);
    }

    #[test]
    fn private_data_never_enters_recovery() {
        let dir=tempfile::tempdir().unwrap();
        let mut app=Editor::blank();
        app.data_dir=Some(dir.path().into());
        app.set_text("normal draft".into());
        app.new_tab(true);
        app.set_text("PRIVATE-TEST-SECRET".into());
        app.checkpoint().unwrap();
        let on_disk=fs::read_to_string(dir.path().join("session.json")).unwrap();
        assert!(on_disk.contains("normal draft"));
        assert!(!on_disk.contains("PRIVATE-TEST-SECRET"));
        let mut recovered=Editor::blank();
        recovered.restore(dir.path());
        assert_eq!(recovered.tabs.len(),1);
        assert_eq!(recovered.tabs[0].text,"normal draft");
        assert!(recovered.tabs[0].dirty);
    }

    #[test]
    fn malformed_session_is_not_overwritten() {
        let dir=tempfile::tempdir().unwrap();
        let p=dir.path().join("session.json");
        fs::write(&p,b"broken json").unwrap();
        let mut app=Editor::blank();
        app.data_dir=Some(dir.path().into());
        app.restore(dir.path());
        assert!(app.data_dir.is_none());
        assert!(app.checkpoint().is_err());
        assert_eq!(fs::read(p).unwrap(),b"broken json");
    }

    #[test]
    fn clean_session_reads_disk_not_stale_text() {
        let dir=tempfile::tempdir().unwrap();
        let file=dir.path().join("note.txt");
        fs::write(&file,"before").unwrap();
        let mut app=Editor::blank();
        app.data_dir=Some(dir.path().into());
        app.open(file.clone());
        app.checkpoint().unwrap();
        fs::write(&file,"after").unwrap();
        let mut recovered=Editor::blank();
        recovered.restore(dir.path());
        assert_eq!(recovered.tabs.len(),1);
        assert_eq!(recovered.tabs[0].text,"after");
        assert!(!recovered.tabs[0].dirty);
    }

    #[test]
    fn duplicate_open_reuses_tab_and_external_change_blocks_save() {
        let dir=tempfile::tempdir().unwrap();
        let file=dir.path().join("note.txt");
        fs::write(&file,"initial").unwrap();
        let mut app=Editor::blank();
        app.open(file.clone());
        let count=app.tabs.len();
        app.open(file.clone());
        assert_eq!(app.tabs.len(),count);
        app.set_text("my edit".into());
        fs::write(&file,"external change").unwrap();
        assert!(!app.save_to(app.active,file.clone(),false));
        assert_eq!(fs::read_to_string(file).unwrap(),"external change");
        assert!(app.tabs[app.active].dirty);
    }

    #[test]
    fn save_then_checkpoint_does_not_restore_stale_draft() {
        let dir=tempfile::tempdir().unwrap();
        let p=dir.path().join("note.txt");
        let mut app=Editor::blank();
        app.data_dir=Some(dir.path().into());
        app.set_text("before".into());
        app.checkpoint().unwrap();
        app.set_text("after".into());
        assert!(app.save_to(0,p.clone(),true));
        assert!(!app.tabs[0].dirty);
        app.checkpoint().unwrap();
        let mut recovered=Editor::blank();
        recovered.restore(dir.path());
        assert_eq!(recovered.tabs[0].text,"after");
        assert!(!recovered.tabs[0].dirty);
        assert_eq!(fs::read_to_string(p).unwrap(),"after");
    }

    #[test]
    fn readonly_blocks_transform_and_save() {
        let dir=tempfile::tempdir().unwrap();
        let mut app=Editor::blank();
        app.set_text("original".into());
        app.tabs[0].readonly=true;
        app.set_text("mutated".into());
        assert_eq!(app.tabs[0].text,"original");
        assert!(!app.save_to(0,dir.path().join("no.txt"),true));
    }

    #[test]
    fn highlight_preserves_text_for_both_themes() {
        for dark in [false,true] {
            let s="select * from records; -- comment\nlet n = 12;\n\"日本語\"";
            let job=highlight(s,FontId::monospace(15.),Color32::WHITE,dark,true);
            assert_eq!(job.text,s);
            assert!(job.sections.len()>1);
        }
    }

    #[test]
    fn oversized_encoded_document_cannot_be_saved() {
        let dir=tempfile::tempdir().unwrap();
        let mut app=Editor::blank();
        app.set_text("a".repeat(MAX_FILE/2));
        app.tabs[0].format.encoding=Encoding::Utf16Le;
        let path=dir.path().join("oversize.txt");
        assert!(!app.save_to(0,path.clone(),true));
        assert!(!path.exists());
        assert!(app.tabs[0].dirty);
    }

    #[test]
    fn enter_in_find_selects_without_changing_document() {
        let ctx=egui::Context::default();
        let mut app=Editor::blank();
        let original="Alpha beta alpha\n";
        app.set_text(original.into());
        app.tabs[0].saved=fingerprint(original);
        app.tabs[0].changed();
        app.find=true;
        app.focus_search=true;
        app.query="alpha".into();
        let input=||egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1100.,740.))),..Default::default()};
        let _=ctx.run(input(),|ctx|app.draw(ctx));
        let _=ctx.run(input(),|ctx|app.draw(ctx));
        let mut key=input();
        key.events.push(egui::Event::Key{key:Key::Enter,physical_key:Some(Key::Enter),pressed:true,repeat:false,modifiers:Modifiers::NONE});
        let _=ctx.run(key,|ctx|app.draw(ctx));
        assert_eq!(app.status,"Match selected");
        assert_eq!(app.tabs[0].text,original,"search must never edit the document");
        assert!(!app.tabs[0].dirty);
    }

    #[test]
    fn font_demand_tracks_edits_and_closed_tabs() {
        let mut app=Editor::blank();
        let ctx=egui::Context::default();
        assert_eq!(scripts_for("English SQL and XML"),0);
        assert_eq!(scripts_for("తెలుగు 日本語"),TELUGU|CJK);
        assert_eq!(scripts_for("नमस्ते தமிழ் مرحبا"),DEVANAGARI|TAMIL|ARABIC);
        app.set_text("తెలుగు".into());
        app.refresh_fonts(&ctx,0);
        assert_eq!(app.font_mask,TELUGU);
        app.new_tab(false);
        app.set_text("日本語".into());
        app.refresh_fonts(&ctx,0);
        assert_eq!(app.font_mask,TELUGU|CJK);
        app.remove(0);
        app.refresh_fonts(&ctx,0);
        assert_eq!(app.font_mask,CJK);
        app.set_text("English".into());
        app.refresh_fonts(&ctx,0);
        assert_eq!(app.font_mask,0);
        assert!(!system_fallback_fonts(0).font_data.keys().any(|s|s.starts_with("system-")));
    }

    #[cfg(target_os="macos")]
    #[test]
    fn lazy_font_selection_loads_only_required_fonts() {
        let fonts=system_fallback_fonts(TELUGU);
        assert!(fonts.font_data.contains_key("system-telugu"));
        assert_eq!(fonts.font_data.keys().filter(|s|s.starts_with("system-")).count(),1);
        let ctx=egui::Context::default();
        let mut app=Editor::blank();
        app.set_text("日本語".into());
        let _=ctx.run(egui::RawInput::default(),|ctx|app.draw(ctx));
        let _=ctx.run(egui::RawInput::default(),|ctx|{
            assert!(ctx.fonts(|f|f.has_glyphs(&FontId::monospace(15.),"日本語")));
        });
        app.set_text("English".into());
        let _=ctx.run(egui::RawInput::default(),|ctx|app.draw(ctx));
        let _=ctx.run(egui::RawInput::default(),|ctx|{
            assert!(!ctx.fonts(|f|f.has_glyphs(&FontId::monospace(15.),"日本語")));
        });
        let all=system_fallback_fonts(ALL_SCRIPTS);
        let external_bytes:usize=all.font_data.iter().filter(|(k,_)|k.starts_with("system-")).map(|(_,v)|v.font.len()).sum();
        println!("External fallback font data avoided for ASCII-only documents: {external_bytes} bytes");
    }

    #[cfg(target_os="macos")]
    #[test]
    fn installed_macos_fallbacks_cover_tested_scripts() {
        let ctx=egui::Context::default();
        ctx.set_fonts(system_fallback_fonts(ALL_SCRIPTS));
        let _=ctx.run(egui::RawInput::default(),|ctx|{
            ctx.fonts(|fonts|{
                for family in [egui::FontFamily::Monospace,egui::FontFamily::Proportional] {
                    let font=FontId::new(15.,family);
                    assert!(fonts.has_glyphs(&font,"తెలుగు"),"Telugu glyphs missing");
                    assert!(fonts.has_glyphs(&font,"日本語"),"Japanese glyphs missing");
                    assert!(fonts.has_glyphs(&font,"नमस्ते"),"Devanagari glyphs missing");
                    assert!(fonts.has_glyphs(&font,"தமிழ்"),"Tamil glyphs missing");
                    assert!(fonts.has_glyphs(&font,"مرحبا"),"Arabic glyphs missing");
                }
            });
        });
    }

    // This exercises document I/O and the search engine without timing the GUI.
    #[test]
    fn large_file_core_benchmark() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("large.txt");
        let re=search_regex("needle",false,true,true).unwrap();
        for size in [1024,128*1024,1024*1024,4*1024*1024,MAX_FILE] {
            let mut original="x".repeat(size-8);
            original.push_str(" needle\n");
            fs::write(&path,original.as_bytes()).unwrap();
            let start=Instant::now();
            let bytes=read_bounded(&path).unwrap();
            let (text,fmt)=Format::decode(&bytes).unwrap();
            let open_us=start.elapsed().as_micros();
            assert_eq!(text,original);
            let start=Instant::now();
            let (edited,count)=replace_all(&re,&text,"target",false).unwrap();
            let search_us=start.elapsed().as_micros();
            assert_eq!(count,1);
            assert_eq!(edited.len(),size);
            let start=Instant::now();
            atomic_write(&path,&fmt.encode(&edited)).unwrap();
            let save_us=start.elapsed().as_micros();
            assert_eq!(fs::read(&path).unwrap(),edited.as_bytes());
            println!("CORE BENCH: bytes={size} open_us={open_us} replace_us={search_us} save_us={save_us}");
        }
    }

    #[test]
    fn ui_layout_smoke_light_dark_and_unicode() {
        let ctx=egui::Context::default();
        let mut app=Editor::blank();
        app.set_text("SELECT * FROM cases;\nతెలుగు 😀".into());
        for size in [egui::vec2(640.,360.),egui::vec2(1100.,740.)] {
            for dark in [false,true] {
                app.dark=dark;app.wrap=dark;app.find=dark;app.theme(&ctx);
                let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,size)),..Default::default()};
                let output=ctx.run(input,|ctx|app.draw(ctx));
                assert!(!output.shapes.is_empty());
                assert_eq!(app.tabs[0].text,"SELECT * FROM cases;\nతెలుగు 😀");
            }
        }
    }

    #[test]
    fn paged_search_edit_undo_and_save_preserve_entire_document(){
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("large.txt");
        let mut original="line of synthetic text\n".repeat(15000);
        original.push_str("unique needle here\n");
        fs::write(&path,&original).unwrap();
        let mut app=Editor::blank();
        app.open(path.clone());
        assert!(app.tabs[app.active].paged);
        let ctx=egui::Context::default();
        let input=||egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1100.,740.))),..Default::default()};
        app.query="needle".into();app.find_next(false);
        let _=ctx.run(input(),|ctx|app.draw(ctx));
        let needle=original.find("needle").unwrap();
        assert!(app.tabs[app.active].page.unwrap().contains(needle,needle+6));
        let mut oversized=input();oversized.events.push(egui::Event::Paste("X".repeat(MAX_PAGE_BYTES+1)));
        let _=ctx.run(oversized,|ctx|app.draw(ctx));
        assert_eq!(app.tabs[app.active].text,original);
        assert!(app.status.contains("Input too large"));
        let mut edit=input();edit.events.push(egui::Event::Text("target".into()));
        let _=ctx.run(edit,|ctx|app.draw(ctx));
        let edited=original.replace("needle","target");
        assert_eq!(app.tabs[app.active].text,edited);
        let mut undo=input();
        undo.modifiers=Modifiers::COMMAND;
        undo.events.push(egui::Event::Key{key:Key::Z,physical_key:Some(Key::Z),pressed:true,repeat:false,modifiers:Modifiers::COMMAND});
        let _=ctx.run(undo,|ctx|app.draw(ctx));
        assert_eq!(app.tabs[app.active].text,original);
        app.query="needle".into();app.replacement="target".into();app.replace();
        assert_eq!(app.tabs[app.active].text,edited);
        assert!(app.save_to(app.active,path.clone(),false));
        assert_eq!(fs::read_to_string(path).unwrap(),edited);
    }

    // Run this in separate test processes for comparable measurements; do not
    // stress the machine with full-document geometry at the 8 MiB limit.
    #[test]
    #[ignore = "manual memory benchmark"]
    fn actual_editor_memory_benchmark(){
        let paged=std::env::var("HEXLEAF_PROFILE_MODE").as_deref()!=Ok("full");
        let size=std::env::var("HEXLEAF_PROFILE_BYTES").ok().and_then(|s|s.parse::<usize>().ok()).unwrap_or(1024*1024).min(if paged{MAX_FILE}else{1024*1024});
        let line="SELECT sample FROM synthetic_table WHERE id = 1234567890;\n";
        let mut text=line.repeat(size/line.len());text.push_str(&"x".repeat(size-text.len()));
        let mut app=Editor::blank();app.set_text(text);app.tabs[0].paged=paged;
        println!("mode={} bytes={size}",if paged{"paged"}else{"full"});
        println!("{}",crate::memory_stats::stats("before_context"));
        let ctx=egui::Context::default();
        let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1100.,740.))),..Default::default()};
        let start=Instant::now();let _=ctx.run(input,|ctx|app.draw(ctx));
        println!("{}",crate::memory_stats::stats("after_layout"));
        println!("layout_ms={}",start.elapsed().as_millis());
        assert_eq!(app.tabs[0].text.len(),size);
        if paged{assert!(app.tabs[0].page.unwrap().end<=paged::PAGE_BYTES)}
        std::hint::black_box((&ctx,&app));
    }

    #[test]
    fn close_dialog_keeps_selected_tab_stable() {
        let mut app=Editor::blank();
        app.set_text("dirty".into());
        app.new_tab(false);
        app.request_close(0);
        app.request_close(1);
        assert_eq!(app.close_tab,Some(0));
        assert_eq!(app.tabs.len(),2);
    }
}


// Runs from the installed binary, in a temporary directory. No GUI, network, or real user files.
fn package_self_test(report:&Path)->Result<(),String> {
    let start=Instant::now();
    let dir=tempfile::tempdir().map_err(|e|e.to_string())?;
    let path=dir.path().join("unicode-తెలుగు.txt");
    let sample="SELECT * FROM cases;\nతెలుగు 😀\n";
    let original=Format{encoding:Encoding::Utf16Le,newline:Newline::CrLf}.encode(sample);
    atomic_write(&path,&original).map_err(|e|e.to_string())?;
    let mut app=Editor::blank();
    app.data_dir=Some(dir.path().into());
    app.open(path.clone());
    if app.tabs[app.active].text!=sample{return Err("Unicode open failed".into())}
    let re=search_regex("cases",false,true,true)?;
    let (edited,n)=replace_all(&re,sample,"reports",false)?;
    if n!=1{return Err("Search failed".into())}
    app.set_text(edited.clone());
    if !app.save_to(app.active,path.clone(),false){return Err(app.status.clone())}
    let (saved,fmt)=Format::decode(&read_bounded(&path)?)?;
    if saved!=edited||fmt.encoding!=Encoding::Utf16Le||fmt.newline!=Newline::CrLf{return Err("Encoding preservation failed".into())}
    app.new_tab(false);
    app.set_text("recoverable draft".into());
    app.new_tab(true);
    app.set_text("private test marker".into());
    app.checkpoint()?;
    let json=fs::read_to_string(dir.path().join("session.json")).map_err(|e|e.to_string())?;
    if json.contains("private test marker"){return Err("Private session data leak".into())}
    let mut restored=Editor::blank();
    restored.restore(dir.path());
    if !restored.tabs.iter().any(|t|t.text=="recoverable draft"&&t.dirty){return Err("Recovery failed".into())}
    let mut conflict=Editor::blank();
    conflict.open(path.clone());
    conflict.set_text("edited".into());
    fs::write(&path,"external").map_err(|e|e.to_string())?;
    if conflict.save_to(conflict.active,path.clone(),false)||fs::read_to_string(&path).map_err(|e|e.to_string())?!="external"{return Err("External modification guard failed".into())}
    let large_path=dir.path().join("paged.txt");
    let large="synthetic test line\n".repeat(18000);
    fs::write(&large_path,&large).map_err(|e|e.to_string())?;
    let mut paged=Editor::blank();paged.open(large_path.clone());
    let tab=&mut paged.tabs[paged.active];
    if !tab.paged{return Err("Large file did not select bounded editor".into())}
    let mut page=Page::from_start(&tab.text,8192);
    let expected=format!("{}edited page\n{}",&large[..page.start],&large[page.end..]);
    if !page.replace(&mut tab.text,"edited page\n",MAX_FILE){return Err("Page edit rejected".into())}
    tab.changed();
    if !paged.save_to(paged.active,large_path.clone(),false)||fs::read_to_string(&large_path).map_err(|e|e.to_string())?!=expected{
        return Err("Paged file preservation failed".into())
    }
    let elapsed=start.elapsed().as_millis();
    let payload=serde_json::json!({"status":"passed","platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"version":env!("CARGO_PKG_VERSION"),"elapsed_ms":elapsed,"checks":["unicode_open","search_replace","encoding_preservation","recovery","private_tab_exclusion","external_change_guard","paged_file_preservation"]});
    atomic_write(report,&serde_json::to_vec_pretty(&payload).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}

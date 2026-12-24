#![cfg_attr(all(target_os="windows", not(debug_assertions)), windows_subsystem="windows")]
mod core;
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
struct Tab { id:u64, path:Option<PathBuf>, text:String, format:Format, disk_hash:Option<u64>, saved:u64, private:bool, readonly:bool, cursor:usize, dirty:bool, undo_limit:usize }
impl Tab {
 fn new(id:u64, private:bool)->Self {Self{id,path:None,text:String::new(),format:Format::default(),disk_hash:None,saved:fingerprint(""),private,readonly:false,cursor:0,dirty:false,undo_limit:0}}
 fn name(&self)->String {self.path.as_ref().and_then(|p|p.file_name()).map(|p|p.to_string_lossy().into_owned()).unwrap_or_else(||if self.private {"Private".into()}else{"Untitled".into()})}
 fn changed(&mut self){self.dirty=fingerprint(self.text.as_str())!=self.saved;}
 fn editor_id(&self)->Id {Id::new(("editor",self.id))}
}
struct SearchHit {path:PathBuf,line:usize,preview:String}
struct Editor { tabs:Vec<Tab>, active:usize, serial:u64, dark:bool, wrap:bool, font:f32, data_dir:Option<PathBuf>, _lock:Option<fs::File>, checkpoint:Instant, pending:bool, status:String, close_tab:Option<usize>, quit_prompt:bool, allow_quit:bool, find:bool, query:String,replacement:String,regex:bool,match_case:bool,whole:bool,focus_search:bool, select:Option<(usize,usize)>, goto:bool,line_number:String, folder:Option<PathBuf>, files:Vec<PathBuf>, sidebar:bool, folder_query:String, hits:Vec<SearchHit>, search_rx:Option<mpsc::Receiver<Vec<SearchHit>>>, folder_find:bool, closed_editors:Vec<Id> }
impl Editor {
 fn blank()->Self {
  Self{tabs:vec![Tab::new(1,false)],active:0,serial:2,dark:false,wrap:false,font:15.,data_dir:None,_lock:None,checkpoint:Instant::now(),pending:false,status:"Ready".into(),close_tab:None,quit_prompt:false,allow_quit:false,find:false,query:String::new(),replacement:String::new(),regex:false,match_case:false,whole:false,focus_search:false,select:None,goto:false,line_number:String::new(),folder:None,files:vec![],sidebar:false,folder_query:String::new(),hits:vec![],search_rx:None,folder_find:false,closed_editors:vec![]}
 }
 fn new(cc:&eframe::CreationContext<'_>)->Self {
  let mut app=Self::blank();
  if let Some(dirs)=directories::ProjectDirs::from("org","HexLeaf","HexLeaf Rust") {
    let dir=dirs.data_local_dir().to_path_buf();
    let lock=fs::create_dir_all(&dir).and_then(|_|fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(dir.join("session.lock"))).and_then(|f|{FileExt::try_lock_exclusive(&f)?;Ok(f)});
    match lock {Ok(f)=>{app._lock=Some(f);app.data_dir=Some(dir.clone());app.restore(&dir);},Err(e)=>app.status=format!("Recovery unavailable: {e}. Save tabs explicitly.")}
  }
  for arg in std::env::args_os().skip(1) { let path=PathBuf::from(arg); if path.is_file(){app.open(path)} } app.theme(&cc.egui_ctx); app
 }
 fn theme(&self,ctx:&egui::Context){let mut v=if self.dark{egui::Visuals::dark()}else{egui::Visuals::light()};v.selection.bg_fill=if self.dark{Color32::from_rgb(32,90,91)}else{Color32::from_rgb(193,228,221)};ctx.set_visuals(v);}
 fn restore(&mut self,dir:&Path){let path=dir.join("session.json");if !path.exists(){return} let result=fs::File::open(&path).and_then(|f|{if f.metadata()?.len()>MAX_WORKSPACE as u64*6{return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,"Session too large"))}serde_json::from_reader::<_,Session>(f).map_err(std::io::Error::other)}); match result {Ok(s)=>{self.dark=s.dark;self.wrap=s.wrap;self.font=s.font.clamp(10.,28.);let mut restored=Vec::new();let mut total=0;for st in s.tabs.into_iter().take(100){let fresh=st.path.as_ref().and_then(|p|read_bounded(p).ok()).and_then(|b|Format::decode(&b).ok().map(|(t,f)|(t,f,fingerprint(&b))));let dirty=st.draft.is_some();let (text,format,disk_hash)=if let Some(draft)=st.draft{(draft,st.format,st.disk_hash)}else if let Some(f)=fresh{(f.0,f.1,Some(f.2))}else{continue};if text.len()>MAX_FILE||total+text.len()>MAX_WORKSPACE{self.status="Some recovery tabs exceeded memory limits. Recovery disabled to preserve the original session.".into();self.data_dir=None;continue}total+=text.len();let saved=if dirty{0}else{fingerprint(text.as_str())};restored.push(Tab{id:self.serial,path:st.path,text,format,disk_hash,saved,private:false,readonly:st.readonly,cursor:st.cursor,dirty,undo_limit:0});self.serial+=1;}if !restored.is_empty(){self.tabs=restored;self.active=s.active.min(self.tabs.len()-1);let p=self.tabs[self.active].cursor;self.select=Some((p,p));}},Err(e)=>{self.status=format!("Session could not be loaded and will not be overwritten: {e}");self.data_dir=None;}}}
 fn checkpoint(&mut self)->Result<(),String>{let Some(dir)=&self.data_dir else{return Err("Recovery disabled".into())};let active=self.tabs[..=self.active].iter().filter(|t|!t.private&&(t.path.is_some()||t.dirty)).count().saturating_sub(1);let tabs=self.tabs.iter().filter(|t|!t.private && (t.path.is_some()||t.dirty)).map(|t|SavedTabRef{path:t.path.as_deref(),draft:t.dirty.then_some(t.text.as_str()),format:t.format,disk_hash:t.disk_hash,cursor:t.cursor,readonly:t.readonly}).collect();let session=SessionRef{tabs,active,dark:self.dark,wrap:self.wrap,font:self.font};atomic_write_with(&dir.join("session.json"),|file|{let mut writer=std::io::BufWriter::new(file);serde_json::to_writer(&mut writer,&session).map_err(std::io::Error::other)?;std::io::Write::flush(&mut writer)}).map_err(|e|e.to_string())?;self.pending=false;self.checkpoint=Instant::now();Ok(())}
 fn new_tab(&mut self,private:bool){if self.tabs.len()>=100{self.status="Maximum 100 tabs".into();return}self.tabs.push(Tab::new(self.serial,private));self.serial+=1;self.active=self.tabs.len()-1;self.pending=true;self.select=Some((0,0));}
 fn open_dialog(&mut self){if let Some(paths)=rfd::FileDialog::new().pick_files(){for p in paths{self.open(p)}}}
 fn open(&mut self,path:PathBuf){let path=fs::canonicalize(&path).unwrap_or(path);if let Some(i)=self.tabs.iter().position(|t|t.path.as_ref()==Some(&path)&&!t.private){self.active=i;return}if self.tabs.len()>=100{self.status="Maximum 100 tabs".into();return}match read_bounded(&path).and_then(|b|{let (text,format)=Format::decode(&b)?;Ok((text,format,fingerprint(&b)))}){Ok((text,format,h))=>{if self.tabs.iter().map(|t|t.text.len()).sum::<usize>()+text.len()>MAX_WORKSPACE{self.status="Workspace limit reached; close tabs first".into();return}let saved=fingerprint(text.as_str());self.tabs.push(Tab{id:self.serial,path:Some(path),text,format,disk_hash:Some(h),saved,private:false,readonly:false,cursor:0,dirty:false,undo_limit:0});self.serial+=1;self.active=self.tabs.len()-1;self.pending=true;self.select=Some((0,0));self.status="Opened file".into()},Err(e)=>self.status=e}}
 fn save(&mut self,i:usize,as_new:bool)->bool {let tab=&mut self.tabs[i];if tab.readonly{self.status="Tab is read-only".into();return false}let choose=as_new||tab.path.is_none();let path=if choose {let Some(p)=rfd::FileDialog::new().set_file_name(tab.name()).save_file() else{return false};p}else{tab.path.clone().unwrap()};self.save_to(i,path,choose) }
 fn save_to(&mut self,i:usize,path:PathBuf,choose:bool)->bool {let tab=&mut self.tabs[i];if tab.readonly{self.status="Tab is read-only".into();return false}if !choose {match read_bounded(&path){Ok(b) if Some(fingerprint(&b))==tab.disk_hash=>{},_=>{self.status="File changed on disk or is missing. Use Save As to preserve your edits.".into();return false}}}if tab.text.contains('\0'){self.status="Text contains a NUL character and cannot be safely reopened".into();return false}let bytes=tab.format.encode(&tab.text);if bytes.len()>MAX_FILE{self.status="Encoded document exceeds 8 MiB; reduce its size before saving".into();return false}match atomic_write(&path,&bytes){Ok(())=>{tab.path=Some(fs::canonicalize(&path).unwrap_or(path));tab.saved=fingerprint(tab.text.as_str());tab.disk_hash=Some(fingerprint(&bytes));tab.dirty=false;self.pending=true;self.status="Saved".into();true},Err(e)=>{self.status=format!("Save failed: {e}");false}}}
 fn save_all(&mut self){for i in 0..self.tabs.len(){if self.tabs[i].dirty&&!self.tabs[i].readonly&&!self.save(i,false){break}}}
 fn request_close(&mut self,i:usize){if self.close_tab.is_some()||self.quit_prompt{return}if self.tabs[i].dirty{self.close_tab=Some(i)}else{self.remove(i)}}
 fn remove(&mut self,i:usize){self.closed_editors.push(self.tabs[i].editor_id());self.tabs.remove(i);if self.tabs.is_empty(){self.tabs.push(Tab::new(self.serial,false));self.serial+=1;}self.active=if self.active>i{self.active-1}else{self.active.min(self.tabs.len()-1)};self.close_tab=None;self.pending=true;self.select=None;}
 fn request_quit(&mut self,ctx:&egui::Context){let needs=self.tabs.iter().any(|t|t.dirty&&(t.private||self.data_dir.is_none()));if needs{self.quit_prompt=true;return}if self.data_dir.is_some(){if let Err(e)=self.checkpoint(){self.status=format!("Recovery write failed: {e}");self.quit_prompt=true;return}}self.allow_quit=true;ctx.send_viewport_cmd(ViewportCommand::Close);}
 fn find_next(&mut self,reverse:bool){let re=match search_regex(&self.query,self.regex,self.match_case,self.whole){Ok(r)=>r,Err(e)=>{self.status=e;return}};let t=&self.tabs[self.active];let byte=char_to_byte(&t.text,t.cursor);let found=if reverse{re.find_iter(&t.text).take_while(|m|m.start()<byte).last().or_else(||re.find_iter(&t.text).last())}else{re.find_at(&t.text,byte).or_else(||re.find(&t.text))};if let Some(m)=found{self.select=Some((byte_to_char(&t.text,m.start()),byte_to_char(&t.text,m.end())));self.status="Match selected".into()}else{self.status="No matches".into()}}
 fn replace(&mut self){if self.tabs[self.active].readonly{return}let result=search_regex(&self.query,self.regex,self.match_case,self.whole).and_then(|r|replace_all(&r,&self.tabs[self.active].text,&self.replacement,self.regex));match result{Ok((text,n))=>{self.set_text(text);self.status=format!("Replaced {n} matches")},Err(e)=>self.status=e}}
 fn set_text(&mut self,text:String){if self.tabs[self.active].readonly{return}let others=self.tabs.iter().enumerate().filter(|(i,_)|*i!=self.active).map(|(_,t)|t.text.len()).sum::<usize>();if text.len()>MAX_FILE||others+text.len()>MAX_WORKSPACE{self.status="Edit exceeds workspace limits".into();return}self.tabs[self.active].text=text;self.tabs[self.active].changed();self.pending=true;}
 fn folder(&mut self){if let Some(path)=rfd::FileDialog::new().pick_folder(){self.files=walkdir::WalkDir::new(&path).max_depth(12).into_iter().filter_entry(|e|e.depth()==0||!e.file_name().to_string_lossy().starts_with('.')).filter_map(Result::ok).filter(|e|e.file_type().is_file()).take(5000).map(|e|e.into_path()).collect();self.files.sort();self.folder=Some(path);self.sidebar=true;}}
 fn folder_search(&mut self){let Some(root)=self.folder.clone()else{self.status="Open a folder first".into();return};let re=match search_regex(&self.folder_query,self.regex,self.match_case,self.whole){Ok(r)=>r,Err(e)=>{self.status=e;return}};let(tx,rx)=mpsc::channel();self.search_rx=Some(rx);self.hits.clear();std::thread::spawn(move||{let mut hits=Vec::new();for entry in walkdir::WalkDir::new(root).max_depth(12).into_iter().filter_entry(|e|e.depth()==0||!e.file_name().to_string_lossy().starts_with('.')).filter_map(Result::ok).filter(|e|e.file_type().is_file()).take(5000){if let Ok(bytes)=read_bounded(entry.path()){if let Ok((text,_))=Format::decode(&bytes){for (i,line) in text.lines().enumerate(){if re.is_match(line){hits.push(SearchHit{path:entry.path().into(),line:i+1,preview:line.chars().take(160).collect()});if hits.len()>=1000{break}}}}}if hits.len()>=1000{break}}let _=tx.send(hits);});}
 fn goto_line(&mut self,line:usize){let t=&self.tabs[self.active];let offset=t.text.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum::<usize>();let c=byte_to_char(&t.text,offset);self.select=Some((c,c));}
 fn shortcuts(&mut self,ctx:&egui::Context){if self.close_tab.is_some()||self.quit_prompt{return}let command=Modifiers::COMMAND;let shift=Modifiers::COMMAND|Modifiers::SHIFT;let pressed=|m,k|ctx.input_mut(|i|i.consume_key(m,k));if pressed(shift,Key::N){self.new_tab(true)}else if pressed(command,Key::N){self.new_tab(false)}if pressed(command,Key::O){self.open_dialog()}if pressed(shift,Key::S){self.save(self.active,true);}else if pressed(command,Key::S){self.save(self.active,false);}if pressed(command,Key::W){self.request_close(self.active)}if pressed(shift,Key::F){self.folder_find=true}else if pressed(command,Key::F){self.find=true;self.focus_search=true}if pressed(command,Key::G){self.find_next(false)}if pressed(command,Key::L){self.goto=true;self.line_number.clear()}if pressed(command,Key::Q){self.request_quit(ctx)}}
}
impl Editor {
 fn draw(&mut self,ctx:&egui::Context){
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
   ui.separator();ui.horizontal(|ui|{if ui.button("＋ New").clicked(){self.new_tab(false)}if ui.button("Open…").clicked(){self.open_dialog()}if ui.button("Save").clicked(){self.save(self.active,false);}if ui.button("Folder").clicked(){self.folder()}ui.separator();if ui.button("Find").clicked(){self.find=!self.find;self.focus_search=self.find}if ui.button("Go to line").clicked(){self.goto=true}if ui.button(if self.dark{"Light"}else{"Dark"}).clicked(){self.dark=!self.dark;self.theme(ctx);self.pending=true}});
   ui.separator();egui::ScrollArea::horizontal().id_salt("tabs").show(ui,|ui|{ui.horizontal(|ui|{let mut choice=None;let mut close=None;for(i,t)in self.tabs.iter().enumerate(){let label=format!("{}{}{}",if t.private{"◈ "}else{""},t.name(),if t.dirty{" •"}else{""});ui.group(|ui|{if ui.selectable_label(i==self.active,label).on_hover_text(t.path.as_ref().map(|p|p.display().to_string()).unwrap_or_default()).clicked(){choice=Some(i)}if ui.small_button("×").clicked(){close=Some(i)}});}if let Some(i)=choice{self.active=i;self.pending=true;self.select=None}if let Some(i)=close{self.request_close(i)}if ui.small_button("+").clicked(){self.new_tab(false)}})});
   if self.find{ui.separator();ui.horizontal(|ui|{ui.label("Find");let r=ui.add(TextEdit::singleline(&mut self.query).desired_width(220.));if self.focus_search{r.request_focus();self.focus_search=false}if ui.button("Next").clicked()||(r.lost_focus()&&ui.input(|i|i.key_pressed(Key::Enter))){self.find_next(false)}if ui.button("Previous").clicked(){self.find_next(true)}ui.checkbox(&mut self.match_case,"Case");ui.checkbox(&mut self.whole,"Word");ui.checkbox(&mut self.regex,"Regex");if ui.button("×").clicked(){self.find=false}});ui.horizontal(|ui|{ui.label("Replace");ui.add(TextEdit::singleline(&mut self.replacement).desired_width(220.));if ui.button("Replace all").clicked(){self.replace()}});}
  });
  if self.sidebar{egui::SidePanel::left("workspace").default_width(220.).resizable(true).show(ctx,|ui|{ui.horizontal(|ui|{ui.strong("Workspace");if ui.small_button("×").clicked(){self.sidebar=false}});if let Some(root)=&self.folder{ui.label(RichText::new(root.file_name().unwrap_or_default().to_string_lossy()).strong());ui.separator();let mut path=None;egui::ScrollArea::vertical().show_rows(ui,22.,self.files.len(),|ui,range|{for i in range{let p=&self.files[i];let name=p.strip_prefix(root).unwrap_or(p).display().to_string();if ui.selectable_label(false,name).clicked(){path=Some(p.clone())}}});if let Some(p)=path{self.open(p)}}else if ui.button("Open folder…").clicked(){self.folder()}});}
  egui::TopBottomPanel::bottom("status").show(ctx,|ui|{let t=&self.tabs[self.active];let b=char_to_byte(&t.text,t.cursor);let before=&t.text[..b];let line=before.bytes().filter(|b|*b==b'\n').count()+1;let col=before.rsplit('\n').next().unwrap_or("").chars().count()+1;ui.horizontal(|ui|{ui.small(&self.status);ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.small(t.format.label());ui.separator();ui.small(format!("Ln {line}, Col {col}"));ui.separator();ui.small(format!("{} bytes",t.text.len()));if t.private{ui.label("Private");}if t.readonly{ui.label("Read only");}});});});
  egui::CentralPanel::default().show(ctx,|ui|{
   let i=self.active;let id=self.tabs[i].editor_id();let max_chars=MAX_FILE.min(MAX_WORKSPACE.saturating_sub(self.tabs.iter().enumerate().filter(|(n,_)|*n!=i).map(|(_,t)|t.text.len()).sum()));let t=&mut self.tabs[i];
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
  if self.goto{let mut open=true;egui::Window::new("Go to line").open(&mut open).collapsible(false).show(ctx,|ui|{let r=ui.text_edit_singleline(&mut self.line_number);if ui.button("Go").clicked()||(r.lost_focus()&&ui.input(|i|i.key_pressed(Key::Enter))){if let Ok(n)=self.line_number.parse(){self.goto_line(n);self.goto=false}else{self.status="Enter a line number".into()}}});if !open{self.goto=false}}
  if self.folder_find{let mut open=true;egui::Window::new("Find in folder").open(&mut open).default_width(650.).show(ctx,|ui|{ui.horizontal(|ui|{ui.text_edit_singleline(&mut self.folder_query);if ui.add_enabled(self.search_rx.is_none(),egui::Button::new("Search")).clicked(){self.folder_search()}if self.search_rx.is_some(){ui.spinner();}});ui.small("Searches saved files in the selected folder, up to 1,000 matching lines.");let mut jump=None;egui::ScrollArea::vertical().max_height(350.).show_rows(ui,42.,self.hits.len(),|ui,range|{for i in range{let h=&self.hits[i];if ui.selectable_label(false,format!("{}:{}\n{}",h.path.display(),h.line,h.preview)).clicked(){jump=Some((h.path.clone(),h.line));}}});if let Some((path,line))=jump{self.open(path.clone());if self.tabs[self.active].path.as_ref().is_some_and(|p|*p==fs::canonicalize(&path).unwrap_or(path)){self.goto_line(line);self.folder_find=false}}});if !open{self.folder_find=false}}
  for id in self.closed_editors.drain(..){ctx.data_mut(|d|d.remove::<egui::widgets::text_edit::TextEditState>(id));}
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
    let elapsed=start.elapsed().as_millis();
    let payload=serde_json::json!({"status":"passed","platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"version":env!("CARGO_PKG_VERSION"),"elapsed_ms":elapsed,"checks":["unicode_open","search_replace","encoding_preservation","recovery","private_tab_exclusion","external_change_guard"]});
    atomic_write(report,&serde_json::to_vec_pretty(&payload).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, hash::{Hash, Hasher}, io::{self, Write}, path::Path};

pub const MAX_FILE: usize = 8 * 1024 * 1024;
pub const MAX_WORKSPACE: usize = 64 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Encoding { #[default] Utf8, Utf8Bom, Utf16Le, Utf16Be }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Newline { #[default] Lf, CrLf, Cr }
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Format { pub encoding: Encoding, pub newline: Newline }
impl Format {
    pub fn label(self) -> String { format!("{} · {}", match self.encoding { Encoding::Utf8=>"UTF-8", Encoding::Utf8Bom=>"UTF-8 BOM", Encoding::Utf16Le=>"UTF-16 LE", Encoding::Utf16Be=>"UTF-16 BE" }, match self.newline { Newline::Lf=>"LF", Newline::CrLf=>"CRLF", Newline::Cr=>"CR" }) }
    pub fn decode(data: &[u8]) -> Result<(String, Self), String> {
        let (encoding, payload) = if data.starts_with(&[0xff,0xfe]) { (Encoding::Utf16Le,&data[2..]) } else if data.starts_with(&[0xfe,0xff]) { (Encoding::Utf16Be,&data[2..]) } else if data.starts_with(&[0xef,0xbb,0xbf]) { (Encoding::Utf8Bom,&data[3..]) } else { (Encoding::Utf8,data) };
        let text = match encoding { Encoding::Utf8 | Encoding::Utf8Bom => String::from_utf8(payload.to_vec()).map_err(|_| "Unsupported encoding; expected UTF-8 or BOM-marked UTF-16".to_owned())?, _ => {
            if payload.len()%2 != 0 { return Err("Incomplete UTF-16 character".into()); }
            let units: Vec<u16> = payload.chunks_exact(2).map(|p| if encoding==Encoding::Utf16Le {u16::from_le_bytes([p[0],p[1]])} else {u16::from_be_bytes([p[0],p[1]])}).collect(); String::from_utf16(&units).map_err(|_|"Invalid UTF-16".to_owned())?
        }};
        if text.contains('\0') { return Err("Binary file cannot be edited as text".into()); }
        let pairs = text.matches("\r\n").count(); let cr = text.matches('\r').count()-pairs; let lf = text.matches('\n').count()-pairs;
        // Preserve mixed line endings literally rather than silently normalizing them.
        if text.len()>MAX_FILE {return Err("Decoded text exceeds the 8 MiB editable limit".into());}
        let newline = if pairs>0 && cr==0 && lf==0 {Newline::CrLf} else if cr>0 && pairs==0 && lf==0 {Newline::Cr} else {Newline::Lf};
        let text = match newline { Newline::CrLf => text.replace("\r\n","\n"), Newline::Cr =>text.replace('\r',"\n"), Newline::Lf=>text };
        Ok((text,Self{encoding,newline}))
    }
    pub fn encode(self, text: &str) -> Vec<u8> {
        let text = match self.newline { Newline::Lf=>std::borrow::Cow::Borrowed(text), Newline::CrLf=>std::borrow::Cow::Owned(text.replace('\n',"\r\n")), Newline::Cr=>std::borrow::Cow::Owned(text.replace('\n',"\r")) };
        match self.encoding { Encoding::Utf8=>text.as_bytes().to_vec(), Encoding::Utf8Bom=>[&[0xef,0xbb,0xbf], text.as_bytes()].concat(), Encoding::Utf16Le|Encoding::Utf16Be=>{let mut out=if self.encoding==Encoding::Utf16Le {vec![0xff,0xfe]} else {vec![0xfe,0xff]}; for u in text.encode_utf16(){out.extend_from_slice(&if self.encoding==Encoding::Utf16Le{u.to_le_bytes()}else{u.to_be_bytes()});} out} }
    }
}
pub fn fingerprint<T: Hash + ?Sized>(data:&T)->u64{let mut hash=std::collections::hash_map::DefaultHasher::new(); data.hash(&mut hash); hash.finish()}
pub fn read_bounded(path:&Path)->Result<Vec<u8>,String>{ use std::io::Read; let file=fs::File::open(path).map_err(|e|e.to_string())?; if !file.metadata().map_err(|e|e.to_string())?.is_file(){return Err("Not a regular file".into())} let mut bytes=Vec::new(); file.take((MAX_FILE+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?; if bytes.len()>MAX_FILE{return Err("File exceeds the 8 MiB editable limit".into())} Ok(bytes)}
pub fn atomic_write_with(path:&Path, write:impl FnOnce(&mut fs::File)->io::Result<()>)->io::Result<()> { let parent=path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")); let mut temp=tempfile::NamedTempFile::new_in(parent)?; if let Ok(meta)=fs::metadata(path){temp.as_file().set_permissions(meta.permissions())?;} write(temp.as_file_mut())?; temp.as_file().sync_all()?; temp.persist(path).map_err(|e|e.error)?; Ok(()) }
pub fn atomic_write(path:&Path, data:&[u8])->io::Result<()> {atomic_write_with(path,|file|file.write_all(data))}
pub fn search_regex(query:&str, regex:bool, case:bool, whole:bool)->Result<Regex,String>{if query.is_empty(){return Err("Enter a search term".into())} let mut pattern=if regex {query.to_owned()}else{regex::escape(query)}; if whole {pattern=format!(r"\b(?:{})\b",pattern);} RegexBuilder::new(&pattern).case_insensitive(!case).size_limit(4*1024*1024).build().map_err(|e|e.to_string())}
pub fn replace_all(re:&Regex,text:&str,replacement:&str,regex:bool)->Result<(String,usize),String>{if text.len()>MAX_FILE||replacement.len()>MAX_FILE{return Err("Replacement input exceeds 8 MiB".into())}let mut out=String::with_capacity(text.len()); let mut end=0; let mut count=0;let dollar_count=if regex{replacement.bytes().filter(|b|*b==b'$').count()}else{0}; for cap in re.captures_iter(text){let m=cap.get(0).unwrap(); let gap=m.start()-end;
 let max_capture=cap.iter().flatten().map(|m|m.end()-m.start()).max().unwrap_or(0);
 let expansion=if regex{replacement.len().saturating_add(dollar_count.saturating_mul(max_capture))}else{replacement.len()};
 if out.len().saturating_add(gap).saturating_add(expansion)>MAX_FILE{return Err("Replacement exceeds safety limit".into())}
 out.push_str(&text[end..m.start()]); if regex {cap.expand(replacement,&mut out)}else{out.push_str(replacement)} end=m.end();count+=1;if out.len()>MAX_FILE||count>500_000{return Err("Replacement exceeds safety limit".into())}}if out.len().saturating_add(text.len()-end)>MAX_FILE{return Err("Replacement exceeds 8 MiB".into())}out.push_str(&text[end..]);if out.len()>MAX_FILE{return Err("Replacement exceeds 8 MiB".into())}Ok((out,count))}
pub fn dedupe(text:&str)->String{let mut seen=HashSet::new(); text.split_inclusive('\n').filter(|line|seen.insert(line.trim_end_matches('\n'))).collect()}
pub fn byte_to_char(text:&str, b:usize)->usize{let mut b=b.min(text.len());while !text.is_char_boundary(b){b-=1;}text[..b].chars().count()}
pub fn char_to_byte(text:&str,c:usize)->usize{text.char_indices().nth(c).map(|(i,_)|i).unwrap_or(text.len())}

#[cfg(test)] mod tests {
 use super::*;
 #[test] fn formats_roundtrip(){for fmt in [Format{encoding:Encoding::Utf8Bom,newline:Newline::CrLf},Format{encoding:Encoding::Utf16Le,newline:Newline::Cr},Format{encoding:Encoding::Utf16Be,newline:Newline::Lf}]{let bytes=fmt.encode("hello\nతెలుగు😀\n");let(t,f)=Format::decode(&bytes).unwrap();assert_eq!(t,"hello\nతెలుగు😀\n");assert_eq!(f.encode(&t),bytes);}}
 #[test] fn mixed_preserved(){let data=b"a\r\nb\nc\r";let(t,f)=Format::decode(data).unwrap();assert_eq!(f.encode(&t),data);}
 #[test] fn literal_replace(){let r=search_regex("a.b",false,false,false).unwrap();assert_eq!(replace_all(&r,"A.B axb a.b","$1",false).unwrap(),("$1 axb $1".into(),2));}
 #[test] fn captures(){let r=search_regex(r"(\w+):(\d+)",true,true,false).unwrap();assert_eq!(replace_all(&r,"x:2","$2-$1",true).unwrap().0,"2-x");}
 #[test] fn unicode_offsets(){assert_eq!(char_to_byte("a😀b",2),5);assert_eq!(byte_to_char("a😀b",5),2);}
 #[test] fn duplicates(){assert_eq!(dedupe("a\nb\na\n"),"a\nb\n");}
 #[test] fn atomic(){let dir=tempfile::tempdir().unwrap();let p=dir.path().join("example");atomic_write(&p,b"first").unwrap();atomic_write(&p,b"second").unwrap();assert_eq!(fs::read(p).unwrap(),b"second");}
}

#[cfg(test)]
mod regression_tests {
    use super::*;

    #[test]
    fn all_encodings_and_line_endings_roundtrip() {
        for encoding in [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be] {
            for newline in [Newline::Lf, Newline::CrLf, Newline::Cr] {
                for sample in ["", "ASCII", "తెలుగు Français 日本語 😀", "a\n\nb\n", "no trailing newline"] {
                    let bytes = Format { encoding, newline }.encode(sample);
                    let (decoded, format) = Format::decode(&bytes).unwrap();
                    assert_eq!(decoded, sample);
                    assert_eq!(format.encode(&decoded), bytes);
                }
            }
        }
    }

    #[test]
    fn invalid_utf8_utf16_and_binary_are_rejected() {
        for bytes in [&[0xff][..], &[0xff,0xfe,0x01], &[0xff,0xfe,0x00,0xd8], b"a\0b", &[0xfe,0xff,0xd8,0x00]] {
            assert!(Format::decode(bytes).is_err(), "{bytes:?}");
        }
    }

    #[test]
    fn decoded_utf16_cannot_expand_beyond_limit() {
        let mut bytes=vec![0xff,0xfe];
        bytes.extend(std::iter::repeat_n([0x2d,0x4e], (MAX_FILE-2)/2).flatten());
        assert!(Format::decode(&bytes).is_err());
    }

    #[test]
    fn character_offsets_never_split_utf8() {
        let text = "é😀A";
        for b in 0..=text.len()+2 {
            let c=byte_to_char(text,b);
            let safe=char_to_byte(text,c);
            assert!(text.is_char_boundary(safe));
            assert!(safe<=b);
        }
    }

    #[test]
    fn regex_error_and_empty_term() {
        assert!(search_regex("",false,true,false).is_err());
        assert!(search_regex("(",true,true,false).is_err());
        assert!(search_regex("(",false,true,false).is_ok());
    }

    #[test]
    fn whole_word_case_and_unicode() {
        let r=search_regex("cat",false,false,true).unwrap();
        assert_eq!(r.find_iter("cat Cat scatter cat_ cats CAT").count(),3);
        let r=search_regex("café",false,false,true).unwrap();
        assert_eq!(r.find_iter("CAFE CAFÉ café").count(),2);
    }

    #[test]
    fn named_and_numbered_captures() {
        let re=search_regex(r"(?P<key>\w+)=(\d+)",true,true,false).unwrap();
        assert_eq!(replace_all(&re,"x=42","$2-${key} $$",true).unwrap(),("42-x $".into(),1));
    }

    #[test]
    fn no_match_does_not_change_file() {
        let r=search_regex("missing",false,true,false).unwrap();
        assert_eq!(replace_all(&r,"a\r\nb\n","x",false).unwrap(),("a\r\nb\n".into(),0));
    }

    #[test]
    fn regex_expansion_is_bounded_before_allocation() {
        let text="a".repeat(1024*1024);
        let re=search_regex("(a+)",true,true,false).unwrap();
        assert!(replace_all(&re,&text,&"$1".repeat(100),true).is_err());
    }

    #[test]
    fn replacement_output_limit_and_match_count() {
        let re=search_regex("a",false,true,false).unwrap();
        assert!(replace_all(&re,&"a".repeat(500_001),"",false).is_err());
        assert!(replace_all(&re,"aa",&"x".repeat(MAX_FILE),false).is_err());
    }

    #[test]
    fn zero_width_replacement_terminates() {
        let re=search_regex("^",true,true,false).unwrap();
        assert_eq!(replace_all(&re,"abc",">",true).unwrap(),(">abc".into(),1));
    }

    #[test]
    fn bounded_read_accepts_exact_limit_and_rejects_more() {
        let dir=tempfile::tempdir().unwrap();
        let p=dir.path().join("file");
        let f=fs::File::create(&p).unwrap();
        f.set_len(MAX_FILE as u64).unwrap();
        assert_eq!(read_bounded(&p).unwrap().len(),MAX_FILE);
        f.set_len(MAX_FILE as u64+1).unwrap();
        assert!(read_bounded(&p).is_err());
        assert!(read_bounded(dir.path()).is_err());
        assert!(read_bounded(&dir.path().join("absent")).is_err());
    }

    #[test]
    fn interrupted_atomic_write_preserves_original() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("data");
        atomic_write(&path,b"original").unwrap();
        let result=atomic_write_with(&path, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("simulated failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(),b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(),1);
    }

    #[test]
    fn unicode_path_and_empty_atomic_write() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("తెలుగు 日本語.txt");
        atomic_write(&path,b"data").unwrap();
        atomic_write(&path,b"").unwrap();
        assert_eq!(read_bounded(&path).unwrap(),b"");
    }

    #[test]
    fn duplicate_line_edge_cases() {
        assert_eq!(dedupe(""),"");
        assert_eq!(dedupe("one"),"one");
        assert_eq!(dedupe("x\n\nx\n"),"x\n\n");
        assert_eq!(dedupe("é\nÉ\né"),"é\nÉ\n");
    }
}

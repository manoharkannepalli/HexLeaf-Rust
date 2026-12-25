//! Byte-bounded editable pages keep egui's per-glyph layout proportional to
//! the current page, not the entire document. The document remains one String.
pub const LARGE_DOCUMENT:usize=256*1024;
pub const PAGE_BYTES:usize=8*1024;
pub const MAX_PAGE_BYTES:usize=64*1024;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Page {pub start:usize,pub end:usize}
fn boundary(text:&str,offset:usize)->usize{
    let mut n=offset.min(text.len());
    while !text.is_char_boundary(n){n-=1;}
    n
}
impl Page{
    pub fn from_start(text:&str,start:usize)->Self{
        let start=boundary(text,start);
        let end=boundary(text,start.saturating_add(PAGE_BYTES));
        Self{start,end}
    }
    pub fn containing(text:&str,anchor:usize)->Self{
        let anchor=boundary(text,anchor);
        let chunk=anchor.min(text.len().saturating_sub(1))/PAGE_BYTES*PAGE_BYTES;
        let start=boundary(text,chunk);
        // Use the next absolute boundary so an anchor at a multibyte
        // boundary is never excluded by the rounded-down page start.
        let end=boundary(text,chunk.saturating_add(PAGE_BYTES));
        Self{start,end:end.max(anchor)}
    }
    pub fn next(self,text:&str)->Self{
        if self.end==text.len(){self}else{Self::from_start(text,self.end)}
    }
    pub fn previous(self,text:&str)->Self{
        if self.start==0{self}else{Self{start:boundary(text,self.start.saturating_sub(PAGE_BYTES)),end:self.start}}
    }
    pub fn contains(self,start:usize,end:usize)->bool{self.start<=start&&end<=self.end}
    pub fn covering(text:&str,start:usize,end:usize)->Self{
        let a=boundary(text,start.min(end));
        let b=boundary(text,start.max(end));
        let mut page=Self::containing(text,a);
        if b>page.end{
            // For a cross-boundary search selection, display as much of the
            // match as fits in a bounded page, beginning at its first byte.
            page=Self::from_start(text,a);
            page.end=page.end.max(boundary(text,b.min(a.saturating_add(MAX_PAGE_BYTES))));
        }
        page
    }
    pub fn replace(&mut self,text:&mut String,replacement:&str,document_limit:usize)->bool{
        if replacement.len()>MAX_PAGE_BYTES || text.len().saturating_sub(self.end-self.start).saturating_add(replacement.len())>document_limit{return false}
        text.replace_range(self.start..self.end,replacement);
        self.end=self.start+replacement.len();
        true
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn pages_reassemble_unicode_exactly(){
        let text="aతెలుగు日本語\n".repeat(3000);
        let mut page=Page::from_start(&text,0);
        let mut combined=String::new();
        loop{
            combined.push_str(&text[page.start..page.end]);
            if page.end==text.len(){break}
            let next=page.next(&text);
            assert!(next.end>page.end);
            assert_eq!(next.previous(&text).end,next.start);
            page=next;
        }
        assert_eq!(combined,text);
        for (i,_) in text.char_indices().step_by(79){
            let p=Page::containing(&text,i);
            assert!(p.contains(i,i));
            assert!(text.is_char_boundary(p.start)&&text.is_char_boundary(p.end));
        }
    }
    #[test]
    fn edit_never_touches_surrounding_bytes_and_respects_limits(){
        let mut text="0123456789".repeat(3000);
        let mut p=Page::from_start(&text,8192);
        let prefix=text[..p.start].to_owned();
        let suffix=text[p.end..].to_owned();
        assert!(p.replace(&mut text,"తెలుగు\n",MAX_PAGE_BYTES));
        assert_eq!(text,format!("{prefix}తెలుగు\n{suffix}"));
        let before=text.clone();
        assert!(!p.replace(&mut text,&"x".repeat(MAX_PAGE_BYTES+1),usize::MAX));
        assert!(!p.replace(&mut text,"large",1));
        assert_eq!(text,before);
    }
}

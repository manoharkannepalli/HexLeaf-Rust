//! Standalone synthetic profiling harness; does not open or modify user files.
//! macOS: run from a dedicated app bundle, output written beside the bundle.
//! CLI: --headless [bytes] measures egui layout without creating a window.
#[path = "../src/memory_stats.rs"]
mod memory_stats;
use memory_stats::stats;

fn main()->eframe::Result<()> {
    use eframe::egui;
    let args:Vec<_>=std::env::args().collect();
    if args.get(1).is_some_and(|s|s=="--headless") {
        let size=args.get(2).and_then(|s|s.parse::<usize>().ok()).unwrap_or(0).min(1024*1024);
        let line="SELECT sample FROM synthetic_table WHERE id = 1234567890;\n";
        let mut text=line.repeat(size/line.len());
        text.push_str(&"x".repeat(size-text.len()));
        println!("{}",stats("before_context"));
        let ctx=egui::Context::default();
        let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1100.,740.))),..Default::default()};
        let start=std::time::Instant::now();
        let _=ctx.run(input,|ctx|{
            egui::CentralPanel::default().show(ctx,|ui|{
                egui::ScrollArea::both().show(ui,|ui|{
                    ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_width(1080.).desired_rows(30));
                });
            });
        });
        println!("{}",stats("after_layout"));
        println!("layout_ms\t{}",start.elapsed().as_millis());
        return Ok(())
    }
    let executable=std::env::current_exe().unwrap();
    let bundle=executable.ancestors().nth(3).unwrap();
    let out=bundle.parent().unwrap().join("graphics-probe.tsv");
    let first=stats("before_window");
    let options=eframe::NativeOptions{
        viewport:egui::ViewportBuilder::default().with_inner_size([1100.,740.]).with_min_inner_size([640.,360.]).with_title("HexLeaf graphics probe"),
        ..Default::default()
    };
    struct Probe{out:std::path::PathBuf, rows:Vec<String>, start:std::time::Instant, next:usize}
    impl eframe::App for Probe {
        fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame) {
            egui::CentralPanel::default().show(ctx,|ui|{ui.label("Graphics-only memory test");});
            let secs=[1,3,5,10];
            if self.next<secs.len()&&self.start.elapsed().as_secs()>=secs[self.next] {
                self.rows.push(stats(&format!("window_{}s",secs[self.next])));
                self.next+=1;
                let _=std::fs::write(&self.out,self.rows.join("\n")+"\n");
            }
            if self.next==secs.len(){ctx.send_viewport_cmd(egui::ViewportCommand::Close)}
            else{ctx.request_repaint_after(std::time::Duration::from_millis(200));}
        }
    }
    eframe::run_native("HexLeaf graphics probe",options,Box::new(move |_|{
        Ok(Box::new(Probe{out,rows:vec!["stage\tphysical_footprint_bytes\trss_bytes".into(),first,stats("context_created")],start:std::time::Instant::now(),next:0}))
    }))
}

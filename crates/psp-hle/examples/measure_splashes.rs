use psp_hle::{cpu::CpuState,memory::PspMemory,interp};
use std::time::Instant;
fn main(){
 let mut cpu=CpuState::new(); let mut mem=PspMemory::new();
 let bytes=std::fs::read("extracted/NPJB40001/PSP_GAME/SYSDIR/EBOOT_DEC.BIN").unwrap();
 cpu.load_elf(&psp_elf::PspElf::parse(&bytes).unwrap(),&mut mem);
 cpu.iso=Some(psp_iso::iso9660::IsoReader::open(std::env::var("MHP3RD_ISO").unwrap()).unwrap());
 let scale=std::env::var("BENCH_SCALE").ok().and_then(|s|s.parse().ok()).unwrap_or(1);cpu.ge.set_resolution_scale(scale);mem.set_scaled_tracking(scale>1);
 let start=Instant::now(); let mut next=0; let mut prev=String::new();
 while cpu.running && start.elapsed().as_secs()<65 {
  interp::run_frame(&mut cpu,&mut mem,300_000); cpu.hle_logs.clear();
  let list=cpu.ge.list_count;
  if list>=next {
   next=list+24;
   let(mut bright,mut outside,mut red,mut chroma)=(0,0,0,0);
   for y in (8..272).step_by(8){for x in (8..480).step_by(8){let c=psp_hle::ge::decode_fb_pixel(&mem,cpu.display_fb_addr,cpu.display_buf_width.max(480),cpu.display_pixel_format,x,y);
    let r=(c&255) as i32;let b=((c>>16)&255) as i32;let g=((c>>8)&255)as i32;if r+b+g>90 {bright+=1;if !(90..=180).contains(&y){outside+=1;}if r>b+80{red+=1;}if (r-b).abs()>30{chroma+=1;}}
   }}
   let scene=if red>700{"title"}else if outside>250{"patch"}else if chroma>5{"capcom"}else if bright>5{"text"}else{"black"};
   if prev!=scene {
    println!("{:.2} {} lists={} pc={:x} insns={}",start.elapsed().as_secs_f32(),scene,list,cpu.pc,cpu.insn_count);
    for (i,t) in cpu.threads.iter().enumerate() {println!("th{} pc={:x} ra={:x} sp={:x} s0-4={:x?}",i,t.pc,t.gpr[31],t.gpr[29],&t.gpr[16..21]);}
    prev=scene.into();if scene=="title"{break}
   }
  }
 }
}

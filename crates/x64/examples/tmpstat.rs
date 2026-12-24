#[path = "../tests/common/mod.rs"]
mod common;
fn main(){ let mut rows=vec![]; let t=std::time::Instant::now(); let mut code=0; let mut insts=0;
 let ms:Vec<_>=(0..2000).map(common::random::module).collect();
 println!("gen {:?}",t.elapsed()); let t=std::time::Instant::now();
 for m in &ms { let i=tanda_x64::compile(m); code+=i.code.len(); for f in &m.funcs { insts+=f.kinds.len(); rows.push(f.blocks.len()); } }
 println!("compile {:?} code {} values {} funcs {} blocks {}",t.elapsed(),code,insts,rows.len(),rows.iter().sum::<usize>());
}

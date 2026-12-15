use sky_audio::bank::*;
use std::collections::*;
fn main(){
 let root=sky_data::testing::sky_root("x").unwrap();
 let a=sky_data::game::install::assets_dir(&root);
 let i=AudioIndex::build(&a,&Default::default()).unwrap();
 let w=sky_data::world::World::load(&root);
 println!("world sounds {}", w.sounds.sounds.len());
 for s in w.sounds.sounds.iter().step_by(130){println!("{:?} {:?} {:?}",s.path,s.label,s.group)}
 for s in &w.seasons {println!("{s:?}")}
 println!("{:?}",i.groups.iter().map(|g|&g.name).collect::<Vec<_>>());
 let mut f=BTreeMap::new(); for s in &i.sounds{ if s.info.name.starts_with("fs_"){for t in s.info.name.split(|c:char|!c.is_ascii_alphabetic()){*f.entry(t.to_string()).or_insert(0)+=1;}}} println!("{f:?}");
 let mut names:Vec<_>=i.sounds.iter().filter(|s|s.category==Category::Music).map(|s|(s.info.name.clone(),s.events.iter().map(|e|i.events[*e as usize].clone()).next())).collect(); names.sort(); for n in names.iter().step_by(13){println!("{n:?}")}
 let mut hit=0; for s in &i.sounds { if s.events.is_empty(){ let n=s.info.name.to_lowercase(); if (4..=n.len()).rev().any(|k| n.is_char_boundary(k)&&w.sounds.find(&n[..k]).is_some()){hit+=1}}} println!("prefix hits {hit}");
}

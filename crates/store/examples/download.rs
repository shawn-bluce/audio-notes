//! Manual check: `cargo run -p an-store --example download -- <path>`
fn main() {
    let p = std::path::PathBuf::from(std::env::args().nth(1).expect("path"));
    println!("dataless before: {}", an_store::download::is_dataless(&p));
    let t = std::time::Instant::now();
    let r = an_store::download::ensure_local(&p, std::time::Duration::from_secs(60));
    println!("result: {r:?} in {:?}", t.elapsed());
    println!("dataless after: {}", an_store::download::is_dataless(&p));
}

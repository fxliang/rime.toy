use ipc_codec_lab::{Result, bench};
#[cfg(windows)]
use ipc_codec_lab::{codec::Codec, model::TextMode};
#[global_allocator]
static ALLOC: bench::CountingAllocator = bench::CountingAllocator;

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let get = |key: &str, default: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or(default.into())
    };
    match args.get(1).map(String::as_str) {
        Some("fork-micro")=>{
            let n=get("--iterations","10000").parse()?;
            println!("{}",serde_json::to_string_pretty(&ipc_codec_lab::fork_compare::micro(n)?)?);
        }
        Some("micro")=>{
            let n=get("--iterations","1000").parse()?;
            println!("{}",serde_json::to_string_pretty(&bench::micro(n)?)?);
        }
        Some("shared-micro")=>{
            let n=get("--iterations","1000").parse()?;
            println!("{}",serde_json::to_string_pretty(&bench::shared_micro(n)?)?);
        }
        #[cfg(windows)]
        Some("pipe")=>{
            watchdog();
            let codec=Codec::parse(&get("--codec","prost"))?;
            let mode=TextMode::parse(&get("--text","utf8"))?;
            let clients=get("--clients","1").parse()?;
            let iterations=get("--iterations","1000").parse()?;
            let mixed=args.iter().any(|s|s=="--mixed");
            let server=get("--server-exe","");
            let direct=args.iter().any(|s|s=="--direct");
            let shared=args.iter().any(|s|s=="--shared");
            println!("{}",serde_json::to_string_pretty(&ipc_codec_lab::pipe::benchmark(codec,mode,clients,iterations,mixed,&server,direct,shared)?)?);
        }
        #[cfg(windows)]
        Some("server")=>{
            watchdog();
            ipc_codec_lab::pipe::server(
                &get("--prefix",""),Codec::parse(&get("--codec","prost"))?,
                TextMode::parse(&get("--text","utf8"))?,get("--clients","1").parse()?,
                args.iter().any(|s|s=="--mixed"))?;
        }
        _=>return Err("usage: ipc-codec-lab micro|shared-micro|fork-micro [--iterations N] | pipe --codec prost|capnp --text utf8|utf16-bytes|utf16-units --clients N --iterations N [--mixed] [--direct [--shared]] [--server-exe PATH]".into()),
    }
    Ok(())
}
#[cfg(windows)]
fn watchdog() {
    // Bound failed connection setup, blocked synchronous I/O and barrier waits.
    // Both parent and server have their own watchdog.
    std::thread::spawn(|| {
        for _ in 0..90 {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        eprintln!("pipe experiment exceeded 90 seconds");
        std::process::exit(2);
    });
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

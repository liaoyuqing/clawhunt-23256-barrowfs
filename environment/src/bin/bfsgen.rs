use barrowfs::image_gen;
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ! {
    eprintln!("usage: bfsgen <preset> <seed> <output-path>");
    eprintln!("presets: {}", image_gen::presets().join(", "));
    std::process::exit(2);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        usage();
    }
    let preset = args[1].as_str();
    let seed: u64 = match args[2].parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("seed must be an unsigned integer");
            return ExitCode::from(2);
        }
    };
    let path = PathBuf::from(&args[3]);
    match image_gen::generate(preset, seed, &path) {
        Ok(summary) => {
            println!(
                "{{\"preset\":\"{}\",\"seed\":{},\"inode_count\":{},\"total_blocks\":{},\"dirent_count\":{},\"bytes\":{},\"crc32c\":\"{}\"}}",
                summary.preset, summary.seed, summary.inode_count, summary.total_blocks,
                summary.dirent_count, summary.bytes, summary.crc32c
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("generation failed: {err}");
            ExitCode::from(1)
        }
    }
}

//! A stand-in for a tool. It replays recorded output or does one small,
//! deterministic thing to the files it is given, so that a fixture case
//! can assert a run without any real tool installed. It is no tool
//! relmap knows: only a fixture's own map declares it.
//!
//! ```text
//! stub --version                    prints "stub $STUB_VERSION" (default 1.2.3)
//! stub replay DIR [ARG…]            prints DIR/stdout and DIR/stderr (%CWD% read as the
//!                                   current directory), sleeps DIR/delay seconds, ends
//!                                   with signal DIR/signal or exit DIR/exit
//! stub exit CODE [LINE…]            prints the lines, ends with CODE
//! stub echo ARG…                    prints each argument on its own line
//! stub cat FILE…                    prints the files
//! stub env [NAME…]                  prints the environment, sorted; or NAME=VALUE for each name set
//! stub split NAME [PIECES]          prints NAME=VALUE on stdout, then on stderr, the value in
//!                                   PIECES writes (default 3) a tenth of a second apart
//! stub encode NAME                  prints the value of NAME as it is, JSON-escaped, URL-encoded,
//!                                   in hex, in base64 and as three HTTP basic credentials
//! stub mode FILE                    prints the permission bits of FILE, in octal
//! stub record NAME…                 prints {"key":"name","value":VALUE} for each variable set, the
//!                                   key the name in lower case with - for _
//! stub hold LOG NAME SECONDS        logs "start NAME" and "end NAME" around a sleep
//! stub slow SECONDS [LINE…]         prints the lines, then sleeps
//! stub stubborn SECONDS             ignores the request to end, then sleeps
//! stub mark FILE [SECONDS]          creates FILE, then sleeps
//! stub big MEBIBYTES                that much on stdout and a quarter of it on stderr
//! stub fmt-check FILE…              names the files that hold BAD; exit 1 if any
//! stub fmt-fix FILE…                rewrites BAD to GOOD in the files
//! stub fmt-wide TARGET FILE…        fmt-fix, and also rewrites TARGET
//! stub break FILE…                  rewrites BAD to BROKEN in the files
//! stub compile UNIT…                a file holding BROKEN under a unit is an error; exit 1 if any
//! stub compile-files FILE…          the same, per file
//! stub gen OUT IN…                  empties OUT, writes OUT/all.txt (the inputs joined) and OUT/count.txt
//! stub gen-stray OUT STRAY IN…      gen, and also writes STRAY
//! stub adapter                      turns "PATH MESSAGE" lines on stdin into finding records
//! stub write FILE [LINE…]           writes the lines to FILE, parents made
//! stub append FILE [LINE…]          appends the lines to FILE
//! stub rm PATH…                     removes files and directories
//! stub mv FROM TO                   renames
//! stub cp FROM TO                   copies a file, parents made
//! stub chmod MODE FILE              sets the permission bits, in octal
//! stub subst FILE FROM TO           replaces FROM by TO throughout FILE
//! stub tgz ARCHIVE DIR              packs DIR into a gzip-compressed tar archive
//! stub link DIR NAME…             links each NAME in DIR to the stub
//! NAME ARG…                         linked as NAME: replays a recorded run of the tool NAME
//!                                   from STUB_TOOLS (see `as_tool`)
//! ```

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

fn sleep(seconds: &str) {
    let seconds: f64 = seconds.trim().parse().unwrap_or(0.0);
    std::thread::sleep(Duration::from_secs_f64(seconds.max(0.0)));
}

fn holds(path: &Path, word: &str) -> bool {
    fs::read_to_string(path).is_ok_and(|text| text.contains(word))
}

fn rewrite(path: &Path, from: &str, to: &str) {
    if let Ok(text) = fs::read_to_string(path)
        && text.contains(from)
    {
        let _ = fs::write(path, text.replace(from, to));
    }
}

/// Every file under `dir` that holds `word`, sorted.
fn holding(dir: &Path, word: &str, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        if holds(dir, word) {
            found.push(dir.to_string_lossy().into_owned());
        }
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            holding(&path, word, found);
        } else if holds(&path, word) {
            found.push(path.to_string_lossy().into_owned());
        }
    }
}

fn write_lines(path: &str, lines: &[String], append: bool) -> std::io::Result<()> {
    if let Some(parent) = Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    if append {
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(text.as_bytes())
    } else {
        fs::write(path, text)
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Prints DIR/stdout and DIR/stderr, sleeps DIR/delay seconds, and ends
/// with signal DIR/signal or exit DIR/exit.
fn replay(dir: &Path) -> Result<u8, String> {
    replay_rooted(dir, None)
}

/// [`replay`], with `@ROOT@` in the output replaced by `root`.
fn replay_rooted(dir: &Path, root: Option<&str>) -> Result<u8, String> {
    // A recording names the directory it was made in as %CWD%, so
    // absolute paths replay as the case's own.
    let here = std::env::current_dir()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    let part = |name: &str| {
        let bytes = fs::read(dir.join(name)).ok()?;
        let text = match String::from_utf8(bytes) {
            Ok(text) => text.replace("%CWD%", &here),
            Err(error) => return Some(error.into_bytes()),
        };
        Some(match root {
            Some(root) => text.replace("@ROOT@", root).into_bytes(),
            None => text.into_bytes(),
        })
    };
    if let Some(bytes) = part("stdout") {
        let _ = std::io::stdout().write_all(&bytes);
        let _ = std::io::stdout().flush();
    }
    if let Some(bytes) = part("stderr") {
        let _ = std::io::stderr().write_all(&bytes);
    }
    let text =
        |name: &str| part(name).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned());
    if let Some(delay) = text("delay") {
        sleep(&delay);
    }
    if let Some(signal) = text("signal") {
        let _ = Command::new("kill")
            .args(["-s", &signal, &std::process::id().to_string()])
            .status();
        sleep("5");
    }
    if let Some(code) = text("exit") {
        return code.parse().map_err(|_| format!("{code} is no exit code"));
    }
    Ok(0)
}

/// Copies the files below `from` over `to`, parents made.
fn overlay(from: &Path, to: &Path) -> Result<(), String> {
    let io = |error: std::io::Error| format!("{}: {error}", from.display());
    for entry in fs::read_dir(from).map_err(io)?.flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            fs::create_dir_all(&target).map_err(io)?;
            overlay(&source, &target)?;
        } else {
            fs::copy(&source, &target).map_err(io)?;
        }
    }
    Ok(())
}

/// Answers as the tool `name`, linked to the stub under that name: the
/// recorded run ROOT/NAME/KEY of the first root of STUB_TOOLS (roots
/// separated by `:`) that holds one, where KEY is the first argument
/// (`_` when there is none, it names a path, or no recording has it).
/// `@ROOT@` in a recorded output stands for STUB_ROOT, where the
/// recording's absolute paths lay. A recording's `apply/` directory is
/// copied over the working directory, as the tool's writes; once one was, a recording KEY.after
/// is preferred to KEY, so the check a fixer is followed by can read
/// the tree it left. The write is remembered in the file STUB_STATE
/// names.
fn as_tool(name: &str, args: &[String]) -> Result<u8, String> {
    let roots =
        std::env::var("STUB_TOOLS").map_err(|_| format!("{name}: STUB_TOOLS is not set"))?;
    // Where a write is remembered: STUB_STATE, as each task of a run
    // may have a temporary directory of its own.
    let marker = std::env::var_os("STUB_STATE").map_or_else(
        || std::env::temp_dir().join("stub-tools-applied"),
        Into::into,
    );
    let applied = marker.exists();
    let word = |at: usize| {
        args.get(at)
            .filter(|arg| !arg.is_empty() && !arg.contains('/'))
            .map(String::as_str)
    };
    let first = word(0).unwrap_or("_");
    let mut candidates = Vec::new();
    if let (Some(first), Some(second)) = (word(0), word(1)) {
        candidates.push(format!("{first}.{second}"));
    }
    candidates.push(first.to_owned());
    candidates.push("_".to_owned());
    let mut keys = Vec::new();
    for key in candidates {
        if applied {
            keys.push(format!("{key}.after"));
        }
        keys.push(key);
    }
    for root in roots.split(':').filter(|root| !root.is_empty()) {
        for key in &keys {
            let dir = Path::new(root).join(name).join(key);
            if !dir.is_dir() {
                continue;
            }
            let apply = dir.join("apply");
            if apply.is_dir() {
                overlay(&apply, Path::new("."))?;
                fs::write(&marker, "").map_err(|error| error.to_string())?;
            }
            return replay_rooted(&dir, std::env::var("STUB_ROOT").ok().as_deref());
        }
    }
    Err(format!(
        "{name}: no recording answers {first} under {roots}"
    ))
}

fn run(command: &str, args: &[String]) -> Result<u8, String> {
    let io = |error: std::io::Error| error.to_string();
    let arg = |at: usize| -> Result<&str, String> {
        args.get(at)
            .map(String::as_str)
            .ok_or_else(|| format!("{command} takes more arguments"))
    };
    match command {
        "--version" => {
            let version = std::env::var("STUB_VERSION").unwrap_or_else(|_| "1.2.3".to_owned());
            println!("stub {version}");
        }
        "replay" => return replay(Path::new(arg(0)?)),
        "exit" => {
            for line in &args[1.min(args.len())..] {
                println!("{line}");
            }
            let code = arg(0)?;
            return code.parse().map_err(|_| format!("{code} is no exit code"));
        }
        "echo" => {
            for line in args {
                println!("{line}");
            }
        }
        "cat" => {
            for path in args {
                let bytes = fs::read(path).map_err(|error| format!("{path}: {error}"))?;
                let _ = std::io::stdout().write_all(&bytes);
            }
        }
        "env" => {
            if args.is_empty() {
                let mut vars: Vec<(String, String)> = std::env::vars().collect();
                vars.sort();
                for (name, value) in vars {
                    println!("{name}={value}");
                }
            } else {
                for name in args {
                    match std::env::var(name) {
                        Ok(value) => println!("{name}={value}"),
                        Err(_) => println!("{name} is not set"),
                    }
                }
            }
        }
        "split" => {
            let name = arg(0)?;
            let pieces: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(3).max(1);
            let value = std::env::var(name).unwrap_or_default();
            let chars: Vec<char> = value.chars().collect();
            let size = chars.len().div_ceil(pieces).max(1);
            let mut out = std::io::stdout();
            let mut err = std::io::stderr();
            for sink in [&mut out as &mut dyn std::io::Write, &mut err] {
                let _ = write!(sink, "{name}=");
                for piece in chars.chunks(size) {
                    let _ = write!(sink, "{}", piece.iter().collect::<String>());
                    let _ = sink.flush();
                    std::thread::sleep(Duration::from_millis(100));
                }
                let _ = writeln!(sink, " (end)");
                let _ = sink.flush();
            }
        }
        "encode" => {
            let value = std::env::var(arg(0)?).unwrap_or_default();
            println!("plain {value}");
            let json: String = value
                .chars()
                .flat_map(|ch| match ch {
                    '"' => vec!['\\', '"'],
                    '\\' => vec!['\\', '\\'],
                    '\n' => vec!['\\', 'n'],
                    other => vec![other],
                })
                .collect();
            println!("json \"{json}\"");
            let url: String = value
                .bytes()
                .map(|byte| {
                    if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                        (byte as char).to_string()
                    } else {
                        format!("%{byte:02X}")
                    }
                })
                .collect();
            println!("url https://example.invalid/?token={url}&x=1");
            let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
            println!("hex {hex}");
            println!("base64 {}", base64(value.as_bytes()));
            for user in ["ci", "deploy", "bot1"] {
                println!(
                    "basic Authorization: Basic {}",
                    base64(format!("{user}:{value}").as_bytes())
                );
            }
        }
        "record" => {
            for name in args {
                if let Ok(value) = std::env::var(name) {
                    let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
                    println!(
                        "{{\"key\":\"{}\",\"value\":\"{}\"}}",
                        quoted(&name.to_ascii_lowercase().replace('_', "-")),
                        quoted(&value)
                    );
                }
            }
        }
        "mode" => {
            use std::os::unix::fs::PermissionsExt;
            let meta = fs::metadata(arg(0)?).map_err(io)?;
            println!("{:o}", meta.permissions().mode() & 0o7777);
        }
        "hold" => {
            let (log, name) = (arg(0)?, arg(1)?);
            write_lines(log, &[format!("start {name}")], true).map_err(io)?;
            sleep(arg(2)?);
            write_lines(log, &[format!("end {name}")], true).map_err(io)?;
        }
        "slow" => {
            for line in &args[1.min(args.len())..] {
                println!("{line}");
            }
            let _ = std::io::stdout().flush();
            sleep(arg(0)?);
        }
        "stubborn" => {
            // The shell ignores the three signals, and so does what it
            // starts: only a kill ends them.
            let script = "trap '' TERM INT HUP; echo started; sleep \"$1\" & wait; sleep \"$1\"";
            let status = Command::new("sh")
                .args(["-c", script, "stubborn", arg(0)?])
                .status()
                .map_err(io)?;
            return Ok(status.code().unwrap_or(1) as u8);
        }
        "mark" => {
            write_lines(arg(0)?, &[], false).map_err(io)?;
            if let Some(seconds) = args.get(1) {
                sleep(seconds);
            }
        }
        "big" => {
            let mebibytes: usize = arg(0)?.parse().map_err(|_| "big takes a size".to_owned())?;
            // 64 bytes a line, 16384 lines a mebibyte.
            let line = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\n";
            let block: Vec<u8> = line.iter().copied().cycle().take(64 * 1024).collect();
            let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
            for _ in 0..mebibytes {
                for chunk in 0..16 {
                    let _ = out.write_all(&block);
                    if chunk % 4 == 0 {
                        let _ = err.write_all(&block);
                    }
                }
            }
        }
        "fmt-check" => {
            let mut code = 0;
            for file in args {
                if holds(Path::new(file), "BAD") {
                    println!("{file}");
                    code = 1;
                }
            }
            return Ok(code);
        }
        "fmt-fix" | "break" | "fmt-wide" => {
            let to = if command == "break" { "BROKEN" } else { "GOOD" };
            let files = if command == "fmt-wide" {
                fs::write(arg(0)?, "rewritten by the fixer\n").map_err(io)?;
                &args[1..]
            } else {
                args
            };
            for file in files {
                rewrite(Path::new(file), "BAD", to);
            }
        }
        "compile" | "compile-files" => {
            let mut code = 0;
            for target in args {
                let mut found = Vec::new();
                holding(Path::new(target), "BROKEN", &mut found);
                for file in found {
                    println!("{file}:1:1: error: does not compile");
                    code = 1;
                }
            }
            return Ok(code);
        }
        "gen" | "gen-stray" => {
            let out = Path::new(arg(0)?);
            let inputs = if command == "gen-stray" {
                fs::write(arg(1)?, "stray\n").map_err(io)?;
                &args[2..]
            } else {
                &args[1..]
            };
            fs::create_dir_all(out).map_err(io)?;
            for entry in fs::read_dir(out).map_err(io)?.flatten() {
                if entry.path().extension().is_some_and(|ext| ext == "txt") {
                    let _ = fs::remove_file(entry.path());
                }
            }
            let mut all = Vec::new();
            for input in inputs {
                all.extend(fs::read(input).map_err(|error| format!("{input}: {error}"))?);
            }
            fs::write(out.join("all.txt"), all).map_err(io)?;
            fs::write(out.join("count.txt"), format!("{}\n", inputs.len())).map_err(io)?;
        }
        "adapter" => {
            let mut input = String::new();
            std::io::stdin().read_to_string(&mut input).map_err(io)?;
            for line in input.lines() {
                let Some((path, message)) = line.trim().split_once(' ') else {
                    continue;
                };
                println!(
                    "{{\"type\":\"finding\",\"rule\":\"adapted\",\"severity\":\"warn\",\"path\":{},\"message\":{}}}",
                    json_string(path),
                    json_string(message.trim())
                );
            }
        }
        "write" => write_lines(arg(0)?, &args[1..], false).map_err(io)?,
        "append" => write_lines(arg(0)?, &args[1..], true).map_err(io)?,
        "rm" => {
            for path in args {
                let path = Path::new(path);
                if path.is_dir() {
                    fs::remove_dir_all(path).map_err(io)?;
                } else {
                    fs::remove_file(path).map_err(io)?;
                }
            }
        }
        "mv" => fs::rename(arg(0)?, arg(1)?).map_err(io)?,
        "cp" => {
            let to = Path::new(arg(1)?);
            if let Some(parent) = to.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).map_err(io)?;
            }
            fs::copy(arg(0)?, to).map_err(io)?;
        }
        "chmod" => {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = u32::from_str_radix(arg(0)?, 8).map_err(|_| "chmod takes an octal mode")?;
            fs::set_permissions(arg(1)?, fs::Permissions::from_mode(mode)).map_err(io)?;
        }
        "subst" => {
            let text = fs::read_to_string(arg(0)?).map_err(io)?;
            fs::write(arg(0)?, text.replace(arg(1)?, arg(2)?)).map_err(io)?;
        }
        "link" => {
            // Each name a link to this stub, which then answers as that
            // tool.
            let me = std::env::current_exe().map_err(io)?;
            let dir = Path::new(arg(0)?);
            for name in &args[1..] {
                std::os::unix::fs::symlink(&me, dir.join(name)).map_err(io)?;
            }
        }
        "tgz" => {
            // The entries of the directory, by name, so that the
            // archive's members carry no leading `./`.
            let mut entries: Vec<String> = fs::read_dir(arg(1)?)
                .map_err(io)?
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            entries.sort();
            let status = Command::new("tar")
                .args(["-czf", arg(0)?, "-C", arg(1)?])
                .args(&entries)
                .status()
                .map_err(io)?;
            return Ok(status.code().unwrap_or(1) as u8);
        }
        other => return Err(format!("unknown command '{other}'")),
    }
    Ok(0)
}

/// Standard base64, padded: written here again, so that the fixture
/// does not take the encoding from what it checks.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Linked under another name, the stub answers as that tool.
    let called = std::env::args_os()
        .next()
        .and_then(|path| {
            Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    if !called.is_empty() && called != "stub" && !called.starts_with("relmap-stub") {
        return match as_tool(&called, &args) {
            Ok(code) => ExitCode::from(code),
            Err(message) => {
                eprintln!("stub: {message}");
                ExitCode::from(64)
            }
        };
    }
    let Some((command, rest)) = args.split_first() else {
        eprintln!("stub: no command");
        return ExitCode::from(64);
    };
    match run(command, rest) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("stub: {message}");
            ExitCode::from(64)
        }
    }
}

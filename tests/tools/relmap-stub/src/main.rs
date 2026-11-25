//! A stand-in for a tool: it replays recorded output or does one small,
//! deterministic thing to its files, so fixture cases run without real
//! tools. Linked under another name it replays that tool; see [`run`]
//! for the commands it takes.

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

/// Answers as tool `name`: replays ROOT/NAME/KEY from the first
/// STUB_TOOLS root holding it, applies `apply/`, prefers KEY.after and
/// KEY@DIR in a directory DIR. KEY is the first three `/`-free
/// arguments (else fewer, else `_`).
fn as_tool(name: &str, args: &[String]) -> Result<u8, String> {
    let roots =
        std::env::var("STUB_TOOLS").map_err(|_| format!("{name}: STUB_TOOLS is not set"))?;
    // What a case reads to see which tools were started, and with what.
    if let Ok(log) = std::env::var("STUB_LOG") {
        let mut words = vec![name];
        words.extend(args.iter().map(String::as_str));
        write_lines(&log, &[words.join(" ")], true).map_err(|error| error.to_string())?;
    }
    // STUB_OWNED_DIR names a variable whose directory belongs to the
    // first directory the tool ran in: a later run from another one is
    // refused, as a build directory two projects share would serve one
    // project's artifacts to the other.
    if let Some(dir) = std::env::var("STUB_OWNED_DIR")
        .ok()
        .and_then(std::env::var_os)
    {
        let owner = Path::new(&dir).join("stub-owner");
        let here = std::env::current_dir().map_err(|error| error.to_string())?;
        let here = here.to_string_lossy().into_owned();
        match fs::read_to_string(&owner) {
            Ok(first) if first != here => {
                eprintln!(
                    "{name}: {} belongs to {first}, not {here}",
                    dir.to_string_lossy()
                );
                return Ok(99);
            }
            Ok(_) => {}
            Err(_) => {
                fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
                fs::write(&owner, &here).map_err(|error| error.to_string())?;
            }
        }
    }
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
    let words: Vec<&str> = args
        .iter()
        .filter(|arg| !arg.is_empty() && !arg.contains('/'))
        .map(String::as_str)
        .take(3)
        .collect();
    if let [one, two, three] = words.as_slice() {
        candidates.push(format!("{one}.{two}.{three}"));
    }
    if let (Some(first), Some(second)) = (word(0), word(1)) {
        candidates.push(format!("{first}.{second}"));
    }
    candidates.push(first.to_owned());
    candidates.push("_".to_owned());
    // KEY@DIR answers before KEY where the tool runs in a directory
    // named DIR: one recording for each of the places a tool is run in
    // with the same arguments.
    let here = std::env::current_dir().ok().and_then(|dir| {
        dir.file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    let mut keys = Vec::new();
    for key in candidates {
        let mut forms = Vec::new();
        if applied {
            forms.push(format!("{key}.after"));
        }
        forms.push(key);
        for form in forms {
            if let Some(here) = &here {
                keys.push(format!("{form}@{here}"));
            }
            keys.push(form);
        }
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
            // What a tool writes to a file its caller names in the
            // environment (a report under the run's scratch):
            // env-append/NAME is appended to the file $NAME names.
            let appends = dir.join("env-append");
            if appends.is_dir() {
                let mut names: Vec<_> = fs::read_dir(&appends)
                    .map_err(|error| error.to_string())?
                    .flatten()
                    .map(|entry| entry.file_name())
                    .collect();
                names.sort();
                for name in names {
                    let Some(target) = std::env::var_os(&name) else {
                        return Err(format!(
                            "{}: {} is not set",
                            appends.display(),
                            name.to_string_lossy()
                        ));
                    };
                    let bytes = fs::read(appends.join(&name)).map_err(|error| error.to_string())?;
                    let text = String::from_utf8_lossy(&bytes);
                    let text = match std::env::var("STUB_ROOT") {
                        Ok(root) => text.replace("@ROOT@", &root),
                        Err(_) => text.into_owned(),
                    };
                    let mut file = fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&target)
                        .map_err(|error| error.to_string())?;
                    file.write_all(text.as_bytes())
                        .map_err(|error| error.to_string())?;
                }
            }
            return replay_rooted(&dir, std::env::var("STUB_ROOT").ok().as_deref());
        }
    }
    Err(format!(
        "{name}: no recording answers {first} under {roots}"
    ))
}

/// One item of a stub work store: `STORE/items/FILE`, lines `key=value`;
/// its name is FILE unless a `name` line gives one a file cannot (`a/b`).
#[derive(Default)]
struct WorkItem {
    name: String,
    /// Its work-test directory; a relative one is read from the store.
    dir: Option<String>,
    parent: Option<String>,
    label: Option<String>,
    /// Why its store is not on this device.
    unavailable: Option<String>,
}

fn work_items(store: &Path) -> Result<Vec<WorkItem>, String> {
    let dir = store.join("items");
    let entries = fs::read_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let mut item = WorkItem {
            name: entry.file_name().to_string_lossy().into_owned(),
            ..WorkItem::default()
        };
        let text = fs::read_to_string(entry.path()).map_err(|error| error.to_string())?;
        for line in text.lines() {
            match line.split_once('=') {
                Some(("name", value)) => value.clone_into(&mut item.name),
                Some(("dir", value)) => item.dir = Some(value.to_owned()),
                Some(("parent", value)) => item.parent = Some(value.to_owned()),
                Some(("label", value)) => item.label = Some(value.to_owned()),
                Some(("unavailable", value)) => item.unavailable = Some(value.to_owned()),
                _ => {}
            }
        }
        items.push(item);
    }
    items.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(items)
}

/// A path without `.` and `..`, as written otherwise.
fn lexical(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::RootDir => parts.clear(),
            other => parts.push(other.as_os_str().to_string_lossy().into_owned()),
        }
    }
    format!("/{}", parts.join("/"))
}

/// A stub resolver over $STUB_WORK_STORE: answers items and descendants,
/// exits 1 on an unknown or ambiguous one, logs to $STUB_WORK_LOG.
/// `STORE/fault` breaks the contract: version, malformed, relative,
/// duplicate or document-on-failure.
fn work_resolve(references: &[String]) -> Result<u8, String> {
    let store = std::env::var("STUB_WORK_STORE")
        .map_err(|_| "work-resolve: STUB_WORK_STORE is not set".to_owned())?;
    let store = Path::new(&store);
    if let Ok(log) = std::env::var("STUB_WORK_LOG") {
        let here = std::env::current_dir()
            .map(|dir| dir.to_string_lossy().into_owned())
            .unwrap_or_default();
        let line = format!("work-resolve cwd={here} refs={}", references.join(","));
        write_lines(&log, &[line], true).map_err(|error| error.to_string())?;
    }
    let items = work_items(store)?;
    let fault = fs::read_to_string(store.join("fault"))
        .map(|text| text.trim().to_owned())
        .unwrap_or_default();
    let mut requested: Vec<&str> = Vec::new();
    for reference in references {
        let exact = items.iter().find(|item| &item.name == reference);
        let named = match exact {
            Some(item) => item,
            None => {
                let close: Vec<&WorkItem> = items
                    .iter()
                    .filter(|item| item.name.starts_with(reference.as_str()))
                    .collect();
                match close.as_slice() {
                    [one] => *one,
                    [] => {
                        eprintln!("unknown work reference {reference}");
                        return Ok(1);
                    }
                    several => {
                        let names: Vec<&str> =
                            several.iter().map(|item| item.name.as_str()).collect();
                        eprintln!("ambiguous work reference {reference}: {}", names.join(", "));
                        return Ok(1);
                    }
                }
            }
        };
        if !requested.contains(&named.name.as_str()) {
            requested.push(&named.name);
        }
    }
    // Each requested item, then its descendants by name, depth first;
    // an item reached twice is listed once.
    let mut order: Vec<&WorkItem> = Vec::new();
    let mut pending: Vec<&str> = requested.iter().rev().copied().collect();
    while let Some(name) = pending.pop() {
        if order.iter().any(|item| item.name == name) {
            continue;
        }
        let Some(item) = items.iter().find(|item| item.name == name) else {
            continue;
        };
        order.push(item);
        let children = items
            .iter()
            .filter(|child| child.parent.as_deref() == Some(name));
        pending.extend(children.rev().map(|child| child.name.as_str()));
    }
    let mut dirs = Vec::new();
    let mut unavailable = Vec::new();
    for item in order {
        if let Some(reason) = &item.unavailable {
            unavailable.push(format!(
                "{{\"ref\":{},\"reason\":{}}}",
                json_string(&item.name),
                json_string(reason)
            ));
            continue;
        }
        let Some(dir) = &item.dir else { continue };
        let dir = if fault == "relative" || dir.starts_with('/') {
            dir.clone()
        } else {
            lexical(&store.join(dir))
        };
        let entry = format!(
            "{{\"dir\":{},\"ref\":{},\"label\":{},\"requested\":{}}}",
            json_string(&dir),
            json_string(&item.name),
            json_string(item.label.as_deref().unwrap_or(&item.name)),
            requested.contains(&item.name.as_str())
        );
        if fault == "duplicate" {
            dirs.push(entry.clone());
        }
        dirs.push(entry);
    }
    let version = if fault == "version" { 2 } else { 1 };
    let document = format!(
        "{{\"work_resolve\":{version},\"dirs\":[{}],\"unavailable\":[{}],\"store\":{}}}",
        dirs.join(","),
        unavailable.join(","),
        json_string(&store.to_string_lossy())
    );
    if fault == "malformed" {
        println!("{}", &document[..document.len() / 2]);
        return Ok(0);
    }
    println!("{document}");
    if fault == "document-on-failure" {
        eprintln!("refused, and answered all the same");
        return Ok(1);
    }
    Ok(0)
}

/// Every entry under `dir`, sorted, one line each: a directory, a link
/// with its target, a file with its length and its bytes in hex. Two
/// snapshots are equal exactly when the trees are.
fn snapshot(dir: &Path, shown: &str, out: &mut Vec<String>) -> Result<(), String> {
    let io = |error: std::io::Error| format!("{}: {error}", dir.display());
    let mut entries: Vec<_> = fs::read_dir(dir).map_err(io)?.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = format!("{shown}/{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type().map_err(io)?;
        if kind.is_symlink() {
            let target = fs::read_link(entry.path()).map_err(io)?;
            out.push(format!("l {name} {}", target.display()));
        } else if kind.is_dir() {
            out.push(format!("d {name}"));
            snapshot(&entry.path(), &name, out)?;
        } else {
            let bytes = fs::read(entry.path()).map_err(io)?;
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            out.push(format!("f {name} {} {hex}", bytes.len()));
        }
    }
    Ok(())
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
        "after" => {
            // A sync point between concurrent tasks: wait until FILE
            // holds the line TEXT, at most SECONDS, then run CMD ARGS.
            let (file, text, seconds) = (arg(0)?, arg(1)?, arg(2)?);
            let bound: f64 = seconds
                .parse()
                .map_err(|_| format!("{seconds} is no number of seconds"))?;
            let deadline = std::time::Instant::now() + Duration::from_secs_f64(bound.max(0.0));
            while !fs::read_to_string(file).is_ok_and(|held| held.lines().any(|line| line == text))
            {
                if std::time::Instant::now() >= deadline {
                    return Err(format!("after: {file} never held {text}"));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let rest = &args[3.min(args.len())..];
            let Some((then, then_args)) = rest.split_first() else {
                return Err("after takes a command".to_owned());
            };
            return run(then, then_args);
        }
        "exec" => {
            // A program the tool runs of its own, found on PATH: what a
            // build tool does with its compiler.
            let program = arg(0)?;
            let status = Command::new(program)
                .args(&args[1..])
                .status()
                .map_err(|error| format!("{program}: {error}"))?;
            return Ok(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1));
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
        "work-resolve" => return work_resolve(args),
        "snapshot" => {
            let mut lines = Vec::new();
            snapshot(Path::new(arg(0)?), ".", &mut lines)?;
            write_lines(arg(1)?, &lines, false).map_err(io)?;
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

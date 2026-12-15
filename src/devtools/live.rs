//! Applying a rebuilt mod to a game that is already running.

use std::path::Path;
use std::time::Duration;

use super::jars::{self, Index};
use super::jdwp::{self, Conn, JdwpError};
use crate::util::{Error, Result};

/// What happened to a rebuild.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Classes replaced in the running game.
    pub applied: Vec<String>,
    /// Why the game must be restarted for the rest, if it must.
    pub restart: Vec<String>,
}

impl Outcome {
    pub fn needs_restart(&self) -> bool {
        !self.restart.is_empty()
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", n, if n == 1 { one } else { many })
}

fn short(class_entry: &str) -> String {
    class_entry.trim_end_matches(".class").rsplit('/').next().unwrap_or(class_entry).to_string()
}

/// Compare `new_jar` with what the running game was started from (`baseline`) and swap every
/// changed class that the JVM will accept. Returns what happened and the baseline to compare
/// against next time (classes that were swapped now count as up to date).
pub fn apply_update(port: u16, new_jar: &Path, baseline: &Index) -> Result<(Outcome, Index)> {
    let new = jars::index(new_jar)?;
    let d = jars::diff(baseline, &new);
    let mut out = Outcome::default();
    let mut next = baseline.clone();

    // things a running JVM can never take on
    if !d.added.is_empty() {
        out.restart.push(format!("{} added", plural(d.added.len(), "new class", "new classes")));
    }
    if !d.removed.is_empty() {
        out.restart.push(format!("{} removed", plural(d.removed.len(), "class", "classes")));
    }
    if !d.resources_changed.is_empty() {
        out.restart.push(format!("{} changed inside the jar", plural(d.resources_changed.len(), "resource (assets, lang or data)", "resources (assets, lang or data)")));
    }
    if d.changed.is_empty() {
        return Ok((out, next));
    }

    let mut conn = Conn::connect(port, Duration::from_secs(5)).map_err(|e| Error::new(e.to_string()))?;
    if !conn.can_redefine().map_err(|e| Error::new(e.to_string()))? {
        out.restart.push("this Java cannot replace running code".into());
        return Ok((out, next));
    }

    // which of the changed classes are loaded right now?
    struct Item {
        entry: String,
        ids: Vec<u64>,
        bytes: Vec<u8>,
    }
    let mut loaded: Vec<Item> = Vec::new();
    let mut not_loaded = 0usize;
    for entry in &d.changed {
        let ids = conn.loaded_classes(&jdwp::signature_of(entry)).map_err(|e| Error::new(e.to_string()))?;
        if ids.is_empty() {
            not_loaded += 1;
            continue;
        }
        loaded.push(Item { entry: entry.clone(), ids, bytes: jars::read_entry(new_jar, entry)? });
    }
    if not_loaded > 0 {
        out.restart.push(format!("{} not loaded yet, so the game would still run the old code", plural(not_loaded, "changed class is", "changed classes are")));
    }
    if loaded.is_empty() {
        return Ok((out, next));
    }

    let all: Vec<(u64, &[u8])> = loaded.iter().flat_map(|i| i.ids.iter().map(move |id| (*id, i.bytes.as_slice()))).collect();
    let mark = |next: &mut Index, entry: &str| {
        if let Some(c) = new.classes.get(entry) {
            next.classes.insert(entry.to_string(), *c);
        }
    };
    match conn.redefine(&all) {
        Ok(()) => {
            for i in &loaded {
                out.applied.push(short(&i.entry));
                mark(&mut next, &i.entry);
            }
        }
        Err(JdwpError::Vm(c)) if jdwp::RESTART_CODES.contains(&c) => {
            // one class was refused: apply the ones the JVM does accept, one at a time
            for i in &loaded {
                let defs: Vec<(u64, &[u8])> = i.ids.iter().map(|id| (*id, i.bytes.as_slice())).collect();
                match conn.redefine(&defs) {
                    Ok(()) => {
                        out.applied.push(short(&i.entry));
                        mark(&mut next, &i.entry);
                    }
                    Err(JdwpError::Vm(c)) if jdwp::RESTART_CODES.contains(&c) => {
                        out.restart.push(format!("{}: {}", short(&i.entry), jdwp::describe(c)));
                    }
                    Err(e) => return Err(Error::new(e.to_string())),
                }
            }
        }
        Err(e) => return Err(Error::new(e.to_string())),
    }
    Ok((out, next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devtools::jars::make_jar;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;

    fn have(tool: &str) -> bool {
        Command::new(tool).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-live-{}-{}-{}", tag, std::process::id(), crate::app::now_ms()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// Compile `files` (name, source) and return every produced class file as (entry name, bytes).
    fn compile(dir: &Path, files: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        let src = dir.join("src");
        let out = dir.join("out");
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let mut paths = Vec::new();
        for (n, s) in files {
            std::fs::write(src.join(n), s).unwrap();
            paths.push(src.join(n));
        }
        let st = Command::new("javac").arg("-d").arg(&out).args(&paths).output().unwrap();
        assert!(st.status.success(), "javac: {}", String::from_utf8_lossy(&st.stderr));
        let mut v = Vec::new();
        for e in std::fs::read_dir(&out).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.ends_with(".class") {
                v.push((n, std::fs::read(e.path()).unwrap()));
            }
        }
        v
    }

    fn jar_of(path: &Path, classes: &[(String, Vec<u8>)]) {
        let e: Vec<(&str, &[u8])> = classes.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        make_jar(path, &e);
    }

    const MAIN: &str = "public class Main { public static void main(String[] a) throws Exception { for (int i = 0; i < 400; i++) { System.out.println(\"OUT:\" + Greeter.hello()); System.out.flush(); Thread.sleep(50); } } }";
    fn greeter(body: &str) -> String {
        format!("public class Greeter {{ public static String hello() {{ return \"{}\"; }} {} }}", "VER", body)
    }

    struct Game {
        child: Child,
        lines: mpsc::Receiver<String>,
        port: u16,
    }
    impl Game {
        fn start(jar: &Path) -> Game {
            let port = free_port();
            let mut child = Command::new("java")
                .arg(format!("-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:{}", port))
                .arg("-cp")
                .arg(jar)
                .arg("Main")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let (tx, rx) = mpsc::channel();
            let out = child.stdout.take().unwrap();
            std::thread::spawn(move || {
                for l in BufReader::new(out).lines().map_while(|l| l.ok()) {
                    if tx.send(l).is_err() {
                        return;
                    }
                }
            });
            Game { child, lines: rx, port }
        }
        /// Wait until the game prints `want`.
        fn wait_for(&self, want: &str) -> bool {
            let t = std::time::Instant::now();
            while t.elapsed() < Duration::from_secs(15) {
                if let Ok(l) = self.lines.recv_timeout(Duration::from_millis(200)) {
                    if l.trim() == want {
                        return true;
                    }
                }
            }
            false
        }
    }
    impl Drop for Game {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// The whole promise, against a real JVM: save a change, the running program changes.
    #[test]
    fn a_method_body_change_is_applied_to_a_running_game() {
        if !(have("javac") && have("java")) {
            eprintln!("skipped: needs a JDK");
            return;
        }
        let d = tmp("swap");
        let mk = |ver: &str, extra: &str| {
            let g = greeter(extra).replace("VER", ver);
            compile(&d, &[("Main.java", MAIN), ("Greeter.java", &g)])
        };
        jar_of(&d.join("v1.jar"), &mk("v1", ""));
        let game = Game::start(&d.join("v1.jar"));
        assert!(game.wait_for("OUT:v1"), "the game never printed v1");
        let baseline = jars::index(&d.join("v1.jar")).unwrap();

        // 1. edit a method body
        jar_of(&d.join("v2.jar"), &mk("v2", ""));
        let (o, base2) = apply_update(game.port, &d.join("v2.jar"), &baseline).unwrap();
        assert_eq!(o.applied, vec!["Greeter"], "{o:?}");
        assert!(!o.needs_restart(), "{o:?}");
        assert!(game.wait_for("OUT:v2"), "the running game did not pick up the change");

        // 2. saving the same thing again changes nothing
        let (o, _) = apply_update(game.port, &d.join("v2.jar"), &base2).unwrap();
        assert_eq!(o, Outcome::default());

        // 3. adding a method is something a running JVM cannot take: the game must say so, and keep running
        jar_of(&d.join("v3.jar"), &mk("v3", "public static int extra() { return 1; }"));
        let (o, base3) = apply_update(game.port, &d.join("v3.jar"), &base2).unwrap();
        assert!(o.applied.is_empty(), "{o:?}");
        assert!(o.needs_restart() && o.restart[0].contains("a method was added"), "{o:?}");
        assert!(game.wait_for("OUT:v2"), "a refused change must leave the game running as before");
        // the baseline still describes what is actually running
        assert_eq!(base3.classes, base2.classes);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn new_classes_and_resources_need_a_restart_but_do_not_break_the_game() {
        if !(have("javac") && have("java")) {
            eprintln!("skipped: needs a JDK");
            return;
        }
        let d = tmp("restart");
        let g1 = greeter("").replace("VER", "v1");
        let c1 = compile(&d, &[("Main.java", MAIN), ("Greeter.java", &g1)]);
        jar_of(&d.join("a.jar"), &c1);
        let game = Game::start(&d.join("a.jar"));
        assert!(game.wait_for("OUT:v1"));
        let baseline = jars::index(&d.join("a.jar")).unwrap();

        let mut with_extras: Vec<(String, Vec<u8>)> = c1.clone();
        with_extras.push(("Brand.class".into(), c1[0].1.clone()));
        let mut entries: Vec<(&str, &[u8])> = with_extras.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        entries.push(("assets/mod/lang/en_us.json", b"{}"));
        make_jar(&d.join("b.jar"), &entries);
        let (o, _) = apply_update(game.port, &d.join("b.jar"), &baseline).unwrap();
        assert!(o.applied.is_empty());
        let why = o.restart.join(" | ");
        assert!(why.contains("new class") && why.contains("resource"), "{why}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_class_that_is_not_loaded_yet_is_reported_not_silently_ignored() {
        if !(have("javac") && have("java")) {
            eprintln!("skipped: needs a JDK");
            return;
        }
        let d = tmp("unloaded");
        let g1 = greeter("").replace("VER", "v1");
        let mut c1 = compile(&d, &[("Main.java", MAIN), ("Greeter.java", &g1)]);
        // a second class that Main never uses, so the JVM never loads it
        let lazy = compile(&d, &[("Lazy.java", "public class Lazy { public static int n() { return 1; } }")]);
        c1.extend(lazy);
        jar_of(&d.join("a.jar"), &c1);
        let game = Game::start(&d.join("a.jar"));
        assert!(game.wait_for("OUT:v1"));
        let baseline = jars::index(&d.join("a.jar")).unwrap();
        let lazy2 = compile(&d, &[("Lazy.java", "public class Lazy { public static int n() { return 2; } }")]);
        let mut c2: Vec<(String, Vec<u8>)> = c1.iter().filter(|(n, _)| n != "Lazy.class").cloned().collect();
        c2.extend(lazy2);
        jar_of(&d.join("b.jar"), &c2);
        let (o, _) = apply_update(game.port, &d.join("b.jar"), &baseline).unwrap();
        assert!(o.applied.is_empty(), "{o:?}");
        assert!(o.restart.iter().any(|r| r.contains("not loaded yet")), "{o:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn with_no_game_listening_the_error_is_clear() {
        let d = tmp("nogame");
        make_jar(&d.join("a.jar"), &[("A.class", b"1")]);
        make_jar(&d.join("b.jar"), &[("A.class", b"2")]);
        let base = jars::index(&d.join("a.jar")).unwrap();
        let e = apply_update(free_port(), &d.join("b.jar"), &base).unwrap_err().to_string();
        assert!(e.contains("could not talk to the game"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

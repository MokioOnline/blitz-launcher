//! Finding out what the player was doing, so a restart can drop them back into it.
//!
//! Minecraft 1.20 and newer can start straight into a world or a server (`--quickPlay...`). The
//! world or server is read from the game's own log and its saves folder, so this works with every
//! loader and needs nothing installed in the game.

use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Session {
    /// At a menu, or nothing detectable.
    None,
    /// In a singleplayer world: the world's folder name.
    World(String),
    /// On a server: `host:port`.
    Server(String),
}

impl Session {
    pub fn describe(&self) -> String {
        match self {
            Session::None => "the title screen".into(),
            Session::World(w) => format!("the world \"{}\"", w),
            Session::Server(s) => format!("the server {}", s),
        }
    }
}

/// Read the last thing the log says about where the player is. `newest_world` is the singleplayer
/// world opened most recently (from the saves folder).
pub fn from_log(log: &str, newest_world: Option<String>) -> Session {
    let mut state = Session::None;
    for line in log.lines() {
        if line.contains("Starting integrated minecraft server") {
            state = match &newest_world {
                Some(w) => Session::World(w.clone()),
                None => Session::None,
            };
        } else if line.contains("]: Stopping server") {
            if matches!(state, Session::World(_)) {
                state = Session::None;
            }
        } else if let Some(at) = line.find("]: Connecting to ") {
            let rest = &line[at + "]: Connecting to ".len()..];
            let mut it = rest.trim().splitn(2, ',');
            let host = it.next().unwrap_or("").trim();
            let port = it.next().unwrap_or("").trim();
            if !host.is_empty() && port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() {
                state = Session::Server(format!("{}:{}", host, port));
            }
        }
    }
    state
}

/// The singleplayer world opened most recently: the one whose `session.lock` was touched last.
pub fn newest_world(game_dir: &Path) -> Option<String> {
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for e in fs::read_dir(game_dir.join("saves")).ok()?.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let m = fs::metadata(dir.join("session.lock")).or_else(|_| fs::metadata(dir.join("level.dat"))).ok()?;
        let t = m.modified().ok()?;
        if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
            best = Some((t, e.file_name().to_string_lossy().to_string()));
        }
    }
    best.map(|(_, n)| n)
}

pub fn detect(game_dir: &Path) -> Session {
    // only the tail of the log matters, and it can be large
    let log = fs::read(game_dir.join("logs").join("latest.log"))
        .map(|b| {
            let start = b.len().saturating_sub(2 * 1024 * 1024);
            String::from_utf8_lossy(&b[start..]).to_string()
        })
        .unwrap_or_default();
    from_log(&log, newest_world(game_dir))
}

/// Whether this Minecraft version understands `--quickPlay...` (added in 1.20 / snapshot 23w14a).
pub fn quick_play_supported(mc: &str) -> bool {
    let mc = mc.trim();
    if let Some(rest) = mc.strip_prefix("1.") {
        let minor: u32 = rest.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0);
        return minor >= 20;
    }
    // snapshots are named like 23w14a
    if let Some((yy, rest)) = mc.split_once('w') {
        if let (Ok(y), Some(Ok(w))) = (yy.parse::<u32>(), rest.get(..2).map(|w| w.parse::<u32>())) {
            return y > 23 || (y == 23 && w >= 14);
        }
    }
    // the newer numbering (26.1.2 and on)
    mc.split('.').next().and_then(|n| n.parse::<u32>().ok()).map(|n| n >= 26).unwrap_or(false)
}

/// Game arguments that put the player back where they were, if this version can.
pub fn quick_play_args(mc: &str, s: &Session) -> Vec<String> {
    match s {
        Session::None => Vec::new(),
        Session::World(w) => {
            if quick_play_supported(mc) {
                vec!["--quickPlaySingleplayer".into(), w.clone()]
            } else {
                Vec::new() // older versions cannot open a world from the command line
            }
        }
        Session::Server(addr) => {
            if quick_play_supported(mc) {
                vec!["--quickPlayMultiplayer".into(), addr.clone()]
            } else {
                let (host, port) = addr.rsplit_once(':').unwrap_or((addr.as_str(), "25565"));
                vec!["--server".into(), host.into(), "--port".into(), port.into()]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SP: &str = "[12:00:01] [main/INFO]: Setting user: Steve\n[12:00:09] [Server thread/INFO]: Starting integrated minecraft server version 1.21.1\n[12:00:10] [Server thread/INFO]: Steve joined the game\n";

    #[test]
    fn a_singleplayer_world_is_found_from_the_log_and_the_saves_folder() {
        assert_eq!(from_log(SP, Some("My World".into())), Session::World("My World".into()));
        assert_eq!(from_log(SP, None), Session::None, "no world folder, nothing to rejoin");
    }

    #[test]
    fn leaving_the_world_means_nothing_to_rejoin() {
        let log = format!("{SP}[12:30:00] [Server thread/INFO]: Stopping server\n");
        assert_eq!(from_log(&log, Some("My World".into())), Session::None);
    }

    #[test]
    fn a_server_is_found_from_the_connect_line() {
        let log = "[12:00:00] [Render thread/INFO]: Connecting to play.example.net, 25565\n";
        assert_eq!(from_log(log, None), Session::Server("play.example.net:25565".into()));
        let log = "[12:00:00] [Render thread/INFO]: Connecting to localhost, 25570\n";
        assert_eq!(from_log(log, None), Session::Server("localhost:25570".into()));
    }

    #[test]
    fn the_last_thing_that_happened_wins() {
        // singleplayer, then left it and joined a server
        let log = format!("{SP}[12:30:00] [Server thread/INFO]: Stopping server\n[12:31:00] [Render thread/INFO]: Connecting to a.b, 25565\n");
        assert_eq!(from_log(&log, Some("W".into())), Session::Server("a.b:25565".into()));
        // a server, then opened a world
        let log = format!("[11:00:00] [Render thread/INFO]: Connecting to a.b, 25565\n{SP}");
        assert_eq!(from_log(&log, Some("W".into())), Session::World("W".into()));
    }

    #[test]
    fn junk_and_empty_logs_are_nothing() {
        assert_eq!(from_log("", None), Session::None);
        assert_eq!(from_log("random\n]: Connecting to , \n]: Connecting to host, notaport\n", None), Session::None);
    }

    #[test]
    fn the_newest_world_is_the_one_opened_last() {
        let d = std::env::temp_dir().join(format!("blitz-sess-{}-{}", std::process::id(), crate::app::now_ms()));
        for w in ["Old World", "New World"] {
            fs::create_dir_all(d.join("saves").join(w)).unwrap();
            fs::write(d.join("saves").join(w).join("session.lock"), w).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert_eq!(newest_world(&d).as_deref(), Some("New World"));
        // `detect` puts the log and the folder together
        fs::create_dir_all(d.join("logs")).unwrap();
        fs::write(d.join("logs/latest.log"), SP).unwrap();
        assert_eq!(detect(&d), Session::World("New World".into()));
        assert_eq!(detect(&d.join("missing")), Session::None);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn quick_play_is_offered_only_where_the_version_understands_it() {
        for ok in ["1.20", "1.20.1", "1.21.11", "1.21.1-rc1", "26.1.2", "26.3", "23w14a", "24w05a", "1.20-pre1"] {
            assert!(quick_play_supported(ok), "{ok}");
        }
        for no in ["1.19.4", "1.8.9", "1.12.2", "23w13a", "22w46a", "b1.7.3", "a1.2.6", "1.7.10", ""] {
            assert!(!quick_play_supported(no), "{no}");
        }
    }

    #[test]
    fn the_rejoin_arguments_match_the_version() {
        let w = Session::World("My World".into());
        let s = Session::Server("play.example.net:25565".into());
        assert_eq!(quick_play_args("26.1.2", &w), vec!["--quickPlaySingleplayer", "My World"]);
        assert_eq!(quick_play_args("26.1.2", &s), vec!["--quickPlayMultiplayer", "play.example.net:25565"]);
        // old versions: servers use the classic arguments, worlds cannot be opened from the command line
        assert_eq!(quick_play_args("1.12.2", &s), vec!["--server", "play.example.net", "--port", "25565"]);
        assert!(quick_play_args("1.12.2", &w).is_empty());
        assert!(quick_play_args("26.1.2", &Session::None).is_empty());
    }
}

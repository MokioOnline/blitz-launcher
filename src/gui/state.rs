//! State shared between the window and the background threads.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::app::{App, InstView, Settings};
use crate::auth::AuthState;
use crate::profile::Profile;
use crate::util::Result;

pub struct Toast {
    pub msg: String,
    pub err: bool,
    pub until: Instant,
}

pub struct Shared {
    pub auth: AuthState,
    pub started: bool,
    pub instances: Vec<InstView>,
    /// The Blitz Client instance. Kept apart from `instances` so it never shows up in the launcher's lists.
    pub client: Option<InstView>,
    /// Games that belong to Developer-menu projects; kept out of `instances` too.
    pub dev: Vec<InstView>,
    pub settings: Settings,
    pub data_dir: String,
    pub versions: Arc<Vec<(String, String)>>,
    pub ver_err: String,
    pub profile: Option<Profile>,
    pub toasts: Vec<Toast>,
    pub console_id: String,
    pub logs: Vec<String>,
    pub log_next: usize,
    /// Where the network traffic log was read up to (u64::MAX: not read yet, start with the recent lines).
    pub net_next: u64,
    pub gone: Option<String>,
}

#[derive(Clone)]
pub struct Snap {
    pub auth: AuthState,
    pub instances: Vec<InstView>,
    pub client: Option<InstView>,
    pub dev: Vec<InstView>,
    pub settings: Settings,
    pub data_dir: String,
    pub versions: Arc<Vec<(String, String)>>,
    pub ver_err: String,
    pub profile: Option<Profile>,
    pub gone: Option<String>,
}

#[derive(Clone)]
pub struct Handle {
    pub app: Arc<App>,
    pub sh: Arc<Mutex<Shared>>,
    pub ctx: egui::Context,
}

impl Handle {
    pub fn new(app: Arc<App>, ctx: egui::Context) -> Handle {
        let settings = app.settings();
        let data_dir = app.root.to_string_lossy().to_string();
        let sh = Shared {
            auth: AuthState::default(),
            started: false,
            instances: Vec::new(),
            client: None,
            dev: Vec::new(),
            settings,
            data_dir,
            versions: Arc::new(Vec::new()),
            ver_err: String::new(),
            profile: None,
            toasts: Vec::new(),
            console_id: String::new(),
            logs: Vec::new(),
            log_next: 0,
            net_next: u64::MAX,
            gone: None,
        };
        Handle { app, sh: Arc::new(Mutex::new(sh)), ctx }
    }

    pub fn repaint(&self) {
        self.ctx.request_repaint();
    }

    pub fn toast(&self, msg: impl Into<String>, is_err: bool) {
        let d = if is_err { Duration::from_secs(9) } else { Duration::from_secs(4) };
        {
            let mut s = self.sh.lock().unwrap();
            s.toasts.push(Toast { msg: msg.into(), err: is_err, until: Instant::now() + d });
            if s.toasts.len() > 5 {
                s.toasts.remove(0);
            }
        }
        self.repaint();
    }

    pub fn refresh(&self) {
        let (clients, rest): (Vec<InstView>, Vec<InstView>) =
            self.app.inst_views().into_iter().partition(|v| crate::blitzclient::is_client_instance(&v.inst));
        let (devs, views): (Vec<InstView>, Vec<InstView>) = rest.into_iter().partition(|v| !v.inst.dev_project.is_empty());
        let settings = self.app.settings();
        {
            let mut s = self.sh.lock().unwrap();
            s.instances = views;
            s.client = clients.into_iter().next();
            s.dev = devs;
            s.settings = settings;
        }
        self.repaint();
    }

    /// Toast `ok_msg` if `res` succeeded, otherwise toast its error.
    pub fn report<T>(&self, res: Result<T>, ok_msg: &str) {
        match res {
            Ok(_) => self.toast(ok_msg, false),
            Err(e) => self.toast(e.to_string(), true),
        }
    }

    pub fn spawn<F: FnOnce(Handle) + Send + 'static>(&self, f: F) {
        let h = self.clone();
        std::thread::spawn(move || f(h));
    }

    /// Run `f` off the UI thread, report its error, then refresh.
    pub fn act<F>(&self, f: F)
    where
        F: FnOnce(&Arc<App>) -> Result<()> + Send + 'static,
    {
        self.spawn(move |h| {
            if let Err(e) = f(&h.app) {
                h.toast(e.to_string(), true);
            }
            h.refresh();
        });
    }

    /// Run an account change (skin, cape, name) off the UI thread, then reload the profile
    /// and toast `ok_msg`, or the error.
    pub fn profile_job<F>(&self, ok_msg: &'static str, f: F)
    where
        F: FnOnce(&Arc<App>) -> Result<()> + Send + 'static,
    {
        self.spawn(move |h| {
            match f(&h.app).and_then(|_| h.app.profile()) {
                Ok(p) => {
                    h.sh.lock().unwrap().profile = Some(p);
                    h.toast(ok_msg, false);
                }
                Err(e) => h.toast(e.to_string(), true),
            }
            h.repaint();
        });
    }

    pub fn load_versions(&self) {
        self.spawn(|h| {
            let res = h.app.versions();
            {
                let mut s = h.sh.lock().unwrap();
                match res {
                    Ok(v) => {
                        s.versions = Arc::new(v);
                        s.ver_err = String::new();
                    }
                    Err(e) => {
                        s.versions = Arc::new(Vec::new());
                        s.ver_err = e.to_string();
                    }
                }
            }
            h.repaint();
        });
    }

    pub fn load_profile(&self) {
        self.spawn(|h| match h.app.profile() {
            Ok(p) => {
                h.sh.lock().unwrap().profile = Some(p);
                h.repaint();
            }
            Err(e) => h.toast(e.to_string(), true),
        });
    }

    pub fn set_console(&self, id: &str) {
        let mut s = self.sh.lock().unwrap();
        s.console_id = id.to_string();
        s.logs.clear();
        s.log_next = 0;
        s.net_next = u64::MAX;
    }

    pub fn snapshot(&self) -> Snap {
        let s = self.sh.lock().unwrap();
        Snap {
            auth: s.auth.clone(),
            instances: s.instances.clone(),
            client: s.client.clone(),
            dev: s.dev.clone(),
            settings: s.settings.clone(),
            data_dir: s.data_dir.clone(),
            versions: s.versions.clone(),
            ver_err: s.ver_err.clone(),
            profile: s.profile.clone(),
            gone: s.gone.clone(),
        }
    }

    pub fn start_background(&self) {
        let h = self.clone();
        std::thread::spawn(move || loop {
            let a = h.app.auth_state();
            let mut first = false;
            {
                let mut s = h.sh.lock().unwrap();
                s.auth = a.clone();
                if a.signed_in && !s.started {
                    s.started = true;
                    first = true;
                }
                if !a.signed_in && s.started {
                    s.started = false;
                    s.instances.clear();
                    s.client = None;
                    s.dev.clear();
                    s.profile = None;
                    s.versions = Arc::new(Vec::new());
                }
            }
            let mut wait = Duration::from_millis(1000);
            if a.signed_in {
                if first {
                    h.load_versions();
                    h.load_profile();
                }
                h.refresh();
                wait = Duration::from_millis(2500);
                let busy = {
                    let s = h.sh.lock().unwrap();
                    s.instances.iter().chain(s.client.iter()).chain(s.dev.iter()).any(|i| i.status.state != "idle")
                };
                if busy {
                    wait = Duration::from_millis(600);
                }
            }
            h.repaint();
            std::thread::sleep(wait);
        });

        let h = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            let (id, from, net_from) = {
                let s = h.sh.lock().unwrap();
                (s.console_id.clone(), s.log_next, s.net_next)
            };
            if id.is_empty() {
                continue;
            }
            let (mut lines, next) = h.app.run_for(&id).logs_from(from);
            // the launcher's own network traffic goes into the same console, in the order it happens
            let (net, net_next) = if net_from == u64::MAX { crate::netlog::tail(300) } else { crate::netlog::since(net_from) };
            lines.extend(net);
            let mut s = h.sh.lock().unwrap();
            if s.console_id == id {
                let any = !lines.is_empty();
                s.net_next = net_next;
                s.logs.extend(lines);
                if s.logs.len() > 5000 {
                    let cut = s.logs.len() - 5000;
                    s.logs.drain(..cut);
                }
                s.log_next = next;
                drop(s);
                if any {
                    h.repaint();
                }
            }
        });
    }
}

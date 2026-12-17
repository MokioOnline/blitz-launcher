//! Microsoft -> Xbox Live -> XSTS -> Minecraft sign-in (device code flow).

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::app::App;
use crate::http::{self, Resp};
use crate::util::{self, Error, Result};

/// The one Azure application this launcher signs in with. It is fixed in the program:
/// there is no setting, screen or file that can change it.
pub const MS_CLIENT_ID: &str = "e8d26e79-6a34-4535-a57e-75971ed96360";

const LOGIN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0";
const XBL: &str = "https://user.auth.xboxlive.com";
const XSTS: &str = "https://xsts.auth.xboxlive.com";
pub const MC: &str = "https://api.minecraftservices.com";

/// The signed-in Minecraft account. It is stored on this computer only.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub name: String,
    pub uuid: String,
    pub refresh: String, // Microsoft refresh token
    #[serde(rename = "mcToken")]
    pub mc_token: String, // Minecraft access token
    #[serde(rename = "mcExpires")]
    pub mc_expires: i64, // unix seconds
    /// Mojang texture URL of the skin, only used to draw the player's head in the account menu.
    #[serde(rename = "skinUrl")]
    pub skin_url: String,
}

pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn sign_in_required() -> Error {
    Error::coded("signin_required", "Sign in with your Microsoft account to use Blitz.")
}

/* ------------------------------------------------------------------ */
/* State                                                               */
/* ------------------------------------------------------------------ */

#[derive(Clone, Debug, Default)]
pub struct FlowState {
    pub state: String, // pending | finishing | error
    pub user_code: String,
    pub verify_url: String,
    pub err: String,
    pub err_code: String,
}

pub struct Flow {
    pub st: Mutex<FlowState>,
    pub cancel: AtomicBool,
}

pub struct AuthInner {
    pub acct: Option<Account>,
    pub verified: bool, // true only after Microsoft accepted the sign-in during this run
    pub verify_err: String,
    pub verified_at: Option<Instant>,
    pub flow: Option<Arc<Flow>>,
    /// Other accounts signed in on this computer (the active one is `acct`).
    pub saved: Vec<Account>,
}

impl AuthInner {
    pub fn new(acct: Option<Account>, saved: Vec<Account>) -> AuthInner {
        AuthInner { acct, verified: false, verify_err: String::new(), verified_at: None, flow: None, saved }
    }
}

/// An account that can be switched to, as the window sees it.
#[derive(Clone, Debug, Default)]
pub struct SavedAcct {
    pub name: String,
    pub uuid: String,
    pub skin_url: String,
}

/// What the window needs to know about the sign-in.
#[derive(Clone, Debug, Default)]
pub struct AuthState {
    pub signed_in: bool,
    pub verifying: bool,
    pub name: String,
    pub uuid: String,
    pub skin_url: String,
    /// The other accounts that can be switched to.
    pub saved: Vec<SavedAcct>,
    pub verify_error: String,
    pub flow: Option<FlowState>,
}

pub fn read_account(root: &Path) -> Option<Account> {
    let b = fs::read(root.join("account.json")).ok()?;
    let a: Account = serde_json::from_slice(&b).ok()?;
    if a.name.is_empty() || a.uuid.is_empty() || a.refresh.is_empty() {
        return None;
    }
    Some(a)
}

/// The other saved accounts (`accounts.json`).
pub fn read_saved(root: &Path) -> Vec<Account> {
    let Ok(b) = fs::read(root.join("accounts.json")) else { return Vec::new() };
    let list: Vec<Account> = serde_json::from_slice(&b).unwrap_or_default();
    list.into_iter().filter(|a| !a.name.is_empty() && !a.uuid.is_empty() && !a.refresh.is_empty()).collect()
}

/* ------------------------------------------------------------------ */
/* HTTP helpers                                                        */
/* ------------------------------------------------------------------ */

fn net_err() -> Error {
    Error::coded("network", "Could not reach Microsoft. Check your internet connection.")
}

pub fn send(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<Resp> {
    http::request(http::auth_agent(), method, url, headers, body).map_err(|_| net_err())
}

fn parse<T: DeserializeOwned + Default>(b: &[u8]) -> T {
    serde_json::from_slice(b).unwrap_or_default() // errors surface as empty fields
}

fn post_form(url: &str, pairs: &[(&str, &str)]) -> Result<Resp> {
    let body = http::form_body(pairs);
    send(
        "POST",
        url,
        &[("Content-Type", "application/x-www-form-urlencoded"), ("Accept", "application/json")],
        Some(body.as_bytes()),
    )
}

fn post_json(url: &str, v: &serde_json::Value) -> Result<Resp> {
    let body = serde_json::to_vec(v).unwrap_or_default();
    send("POST", url, &[("Content-Type", "application/json"), ("Accept", "application/json")], Some(&body))
}

/* ------------------------------------------------------------------ */
/* Microsoft -> Xbox Live -> XSTS -> Minecraft                         */
/* ------------------------------------------------------------------ */

#[derive(Deserialize, Default)]
#[serde(default)]
struct Xui {
    uhs: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Claims {
    xui: Vec<Xui>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct XblReply {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "XErr")]
    xerr: i64,
    #[serde(rename = "DisplayClaims")]
    display_claims: Claims,
}

fn xsts_error(x: i64) -> Error {
    match x {
        2148916233 => Error::coded("xbox_no_account", "This Microsoft account has no Xbox profile yet. Sign in once at xbox.com (or create a profile through minecraft.net), then try again."),
        2148916235 => Error::coded("xbox_country", "Xbox Live isn't available in this account's country or region."),
        2148916236 | 2148916237 => Error::coded("xbox_adult", "This account needs adult verification on the Xbox website before it can sign in."),
        2148916238 => Error::coded("xbox_child", "This is a child account. An adult must add it to a Microsoft Family and allow Minecraft before it can sign in."),
        _ => Error::coded("failed", format!("Xbox Live refused the sign-in (code {}).", x)),
    }
}

/// Turn a Microsoft access token into a verified Minecraft Java account.
fn complete_login(ms_access: &str, ms_refresh: &str) -> Result<Account> {
    let r = post_json(
        &format!("{}/user/authenticate", XBL),
        &json!({
            "Properties": {"AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={}", ms_access)},
            "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT"
        }),
    )?;
    let xbl: XblReply = parse(&r.body);
    if r.status != 200 || xbl.token.is_empty() || xbl.display_claims.xui.is_empty() {
        return Err(Error::coded("failed", format!("Xbox Live sign-in failed (HTTP {}).", r.status)));
    }
    let uhs = xbl.display_claims.xui[0].uhs.clone();

    let r = post_json(
        &format!("{}/xsts/authorize", XSTS),
        &json!({
            "Properties": {"SandboxId": "RETAIL", "UserTokens": [xbl.token]},
            "RelyingParty": "rp://api.minecraftservices.com/", "TokenType": "JWT"
        }),
    )?;
    let xsts: XblReply = parse(&r.body);
    if r.status == 401 && xsts.xerr != 0 {
        return Err(xsts_error(xsts.xerr));
    }
    if r.status != 200 || xsts.token.is_empty() {
        return Err(Error::coded("failed", format!("Xbox security token request failed (HTTP {}).", r.status)));
    }

    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct McLogin {
        access_token: String,
        expires_in: i64,
    }
    let r = post_json(
        &format!("{}/authentication/login_with_xbox", MC),
        &json!({"identityToken": format!("XBL3.0 x={};{}", uhs, xsts.token)}),
    )?;
    let mut mc: McLogin = parse(&r.body);
    if r.status == 403 {
        return Err(Error::coded("app_not_approved", "Minecraft refused this app (HTTP 403). New Azure apps must be approved for the Minecraft API before they can sign anyone in. See the setup steps below."));
    }
    if r.status != 200 || mc.access_token.is_empty() {
        return Err(Error::coded("failed", format!("Minecraft sign-in failed (HTTP {}).", r.status)));
    }
    if mc.expires_in <= 0 {
        mc.expires_in = 3600;
    }

    // the profile is what proves this account owns Minecraft: Java Edition
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct ProfSkin {
        state: String,
        url: String,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Prof {
        id: String,
        name: String,
        skins: Vec<ProfSkin>,
    }
    let bearer = format!("Bearer {}", mc.access_token);
    let r = send(
        "GET",
        &format!("{}/minecraft/profile", MC),
        &[("Authorization", bearer.as_str()), ("Accept", "application/json")],
        None,
    )?;
    let prof: Prof = parse(&r.body);
    if r.status == 404 {
        return Err(Error::coded("no_game", "This account doesn't have a Minecraft: Java Edition profile. If you own the game, open the official Minecraft launcher once to choose your player name, then sign in again. Otherwise, buy the game on minecraft.net."));
    }
    if r.status != 200 || prof.id.is_empty() || prof.name.is_empty() {
        return Err(Error::coded("failed", format!("Could not read the Minecraft profile (HTTP {}).", r.status)));
    }
    let skin_url = prof
        .skins
        .iter()
        .find(|s| s.state == "ACTIVE")
        .map(|s| crate::profile::texture_url(&s.url))
        .unwrap_or_default();
    Ok(Account {
        name: prof.name,
        uuid: prof.id,
        refresh: ms_refresh.to_string(),
        mc_token: mc.access_token,
        mc_expires: unix_now() + mc.expires_in,
        skin_url,
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TokenReply {
    access_token: String,
    refresh_token: String,
    error: String,
    error_description: String,
}

impl App {
    /* ---------- account storage ---------- */

    fn account_file(&self) -> std::path::PathBuf {
        self.root.join("account.json")
    }

    fn saved_file(&self) -> std::path::PathBuf {
        self.root.join("accounts.json")
    }

    fn write_saved(&self, list: &[Account]) {
        if list.is_empty() {
            let _ = fs::remove_file(self.saved_file());
        } else if let Ok(b) = serde_json::to_vec_pretty(list) {
            let _ = util::write_private(&self.saved_file(), &b);
        }
    }

    /// Store (or, with None, forget) the signed-in account. Only called with an account that
    /// Microsoft and Mojang just confirmed, so it also marks the sign-in as verified.
    /// When a different account was active it is kept in the saved list, so it can be switched back to.
    pub fn set_account(&self, acct: Option<Account>) {
        let saved_now = {
            let mut a = self.auth.lock().unwrap();
            let mut changed = false;
            if let Some(new) = &acct {
                if let Some(old) = a.acct.take() {
                    if old.uuid != new.uuid && !old.uuid.is_empty() && !old.refresh.is_empty() {
                        a.saved.retain(|s| s.uuid != old.uuid);
                        a.saved.push(old);
                        changed = true;
                    }
                }
                let before = a.saved.len();
                a.saved.retain(|s| s.uuid != new.uuid);
                changed |= a.saved.len() != before;
            }
            a.acct = acct.clone();
            a.verified = acct.is_some();
            a.verified_at = Some(Instant::now());
            a.verify_err = String::new();
            if changed {
                Some(a.saved.clone())
            } else {
                None
            }
        };
        if let Some(list) = saved_now {
            self.write_saved(&list);
        }
        match acct {
            None => {
                let _ = fs::remove_file(self.account_file());
            }
            Some(a) => {
                if let Ok(b) = serde_json::to_vec_pretty(&a) {
                    let _ = util::write_private(&self.account_file(), &b);
                }
            }
        }
    }

    /// Stop keeping a saved (not active) account.
    pub fn remove_saved(&self, uuid: &str) {
        let list = {
            let mut a = self.auth.lock().unwrap();
            a.saved.retain(|s| s.uuid != uuid);
            a.saved.clone()
        };
        self.write_saved(&list);
    }

    /// Make a saved account the active one. The account is checked with Microsoft first, so a
    /// dead sign-in never replaces a working one.
    pub fn switch_account(&self, uuid: &str) -> Result<String> {
        let _g = self.refresh_lock.lock().unwrap();
        let target = { self.auth.lock().unwrap().saved.iter().find(|s| s.uuid == uuid).cloned() };
        let target = target.ok_or_else(|| Error::new("That account is not saved any more."))?;
        match self.renew_core(&target) {
            Ok(acct) => {
                let name = acct.name.clone();
                self.set_account(Some(acct));
                Ok(name)
            }
            Err(e) => {
                if e.code == "expired" || e.code == "no_game" {
                    // kept in the list: adding the same account again replaces it, nothing else needs signing in
                    return Err(Error::new(format!(
                        "Microsoft needs you to sign in to {} again (it has been a long time). Press + Add account and sign in once; every other account stays as it is.",
                        target.name
                    )));
                }
                Err(e)
            }
        }
    }

    /// The account, but only if it has been verified online during this run.
    pub fn account(&self) -> Option<Account> {
        let a = self.auth.lock().unwrap();
        if !a.verified {
            return None;
        }
        a.acct.clone()
    }

    pub fn signed_in(&self) -> bool {
        self.account().is_some()
    }

    /// The verified account with a Minecraft token good for at least five more minutes,
    /// renewing it from the Microsoft refresh token when needed.
    pub fn fresh_account(&self) -> Result<Account> {
        let _g = self.refresh_lock.lock().unwrap();
        if let Some(cur) = self.account() {
            if cur.mc_expires - unix_now() > 300 {
                return Ok(cur);
            }
        }
        self.renew_locked()
    }

    /// Ask Microsoft to confirm the stored sign-in. Until it succeeds nothing in the launcher works.
    pub fn verify(&self) {
        let _g = self.refresh_lock.lock().unwrap();
        let _ = self.renew_locked();
    }

    fn renew_locked(&self) -> Result<Account> {
        let cur = { self.auth.lock().unwrap().acct.clone() };
        let cur = cur.ok_or_else(sign_in_required)?;
        let res = self.renew_with(&cur);
        if let Err(e) = &res {
            let mut a = self.auth.lock().unwrap();
            if a.acct.is_some() {
                a.verify_err = e.msg.clone();
            }
        }
        res
    }

    /// Ask Microsoft for a fresh sign-in for `cur`. Changes nothing on this computer; the errors
    /// coded "expired" and "no_game" mean the account can never sign in again.
    fn renew_core(&self, cur: &Account) -> Result<Account> {
        let r = post_form(
            &format!("{}/token", LOGIN),
            &[
                ("client_id", MS_CLIENT_ID),
                ("grant_type", "refresh_token"),
                ("refresh_token", cur.refresh.as_str()),
                ("scope", "XboxLive.signin offline_access"),
            ],
        )?; // offline: stays locked until Microsoft can be reached
        let mut tok: TokenReply = parse(&r.body);
        if !tok.error.is_empty() || r.status != 200 || tok.access_token.is_empty() {
            if tok.error == "invalid_grant" || tok.error == "interaction_required" {
                return Err(Error::coded("expired", "Your Microsoft sign-in expired. Please sign in again."));
            }
            let why = util::first_non_empty(&[&tok.error_description, &tok.error, &format!("HTTP {}", r.status)]);
            return Err(Error::coded("failed", format!("Microsoft refused to renew the sign-in: {}", why)));
        }
        if tok.refresh_token.is_empty() {
            tok.refresh_token = cur.refresh.clone();
        }
        let mut acct = complete_login(&tok.access_token, &tok.refresh_token)?;
        if acct.skin_url.is_empty() {
            acct.skin_url = cur.skin_url.clone();
        }
        Ok(acct)
    }

    fn renew_with(&self, cur: &Account) -> Result<Account> {
        match self.renew_core(cur) {
            Ok(acct) => {
                self.set_account(Some(acct.clone()));
                Ok(acct)
            }
            Err(e) => {
                if e.code == "expired" || e.code == "no_game" {
                    self.set_account(None);
                }
                Err(e)
            }
        }
    }

    /// Checks the stored sign-in at startup (retrying while offline) and re-checks it every half
    /// hour, so a revoked or expired account is signed out while the launcher is open.
    pub fn verify_loop(self: Arc<Self>) {
        loop {
            let (has, ok, at) = {
                let a = self.auth.lock().unwrap();
                (a.acct.is_some(), a.verified, a.verified_at)
            };
            let mut wait = Duration::from_secs(3);
            let stale = at.map(|t| t.elapsed() > Duration::from_secs(30 * 60)).unwrap_or(true);
            if has && (!ok || stale) {
                self.verify();
                let ok2 = self.auth.lock().unwrap().verified;
                if !ok2 {
                    wait = Duration::from_secs(10);
                }
            }
            std::thread::sleep(wait);
        }
    }

    /* ---------- interactive sign-in (device code) ---------- */

    pub fn auth_state(&self) -> AuthState {
        let a = self.auth.lock().unwrap();
        let mut out = AuthState {
            signed_in: a.acct.is_some() && a.verified,
            verifying: a.acct.is_some() && !a.verified,
            ..Default::default()
        };
        if let Some(acct) = &a.acct {
            out.name = acct.name.clone();
            out.uuid = acct.uuid.clone();
            out.skin_url = acct.skin_url.clone();
            if !a.verified {
                out.verify_error = a.verify_err.clone();
            }
        }
        out.saved = a
            .saved
            .iter()
            .map(|s| SavedAcct { name: s.name.clone(), uuid: s.uuid.clone(), skin_url: s.skin_url.clone() })
            .collect();
        if let Some(f) = &a.flow {
            out.flow = Some(f.st.lock().unwrap().clone());
        }
        out
    }

    pub fn start_login(self: &Arc<Self>) -> Result<()> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Dc {
            device_code: String,
            user_code: String,
            verification_uri: String,
            expires_in: u64,
            interval: u64,
            error: String,
            error_description: String,
        }
        let r = post_form(
            &format!("{}/devicecode", LOGIN),
            &[("client_id", MS_CLIENT_ID), ("scope", "XboxLive.signin offline_access")],
        )?;
        let mut dc: Dc = parse(&r.body);
        if r.status != 200 || dc.device_code.is_empty() {
            if dc.error_description.contains("AADSTS700016")
                || dc.error == "unauthorized_client"
                || dc.error == "invalid_client"
            {
                return Err(Error::coded("bad_client_id", "Microsoft doesn't recognise that client ID. Check it, and that the app allows personal Microsoft accounts and public client flows."));
            }
            let why = util::first_non_empty(&[&dc.error_description, &dc.error, &format!("HTTP {}", r.status)]);
            return Err(Error::coded("failed", format!("Microsoft refused to start sign-in: {}", why)));
        }
        if dc.interval < 1 {
            dc.interval = 5;
        }
        if dc.expires_in < 30 {
            dc.expires_in = 900;
        }
        let flow = Arc::new(Flow {
            st: Mutex::new(FlowState {
                state: "pending".into(),
                user_code: dc.user_code.clone(),
                verify_url: dc.verification_uri.clone(),
                ..Default::default()
            }),
            cancel: AtomicBool::new(false),
        });
        {
            let mut a = self.auth.lock().unwrap();
            if let Some(old) = &a.flow {
                old.cancel.store(true, Ordering::SeqCst);
            }
            a.flow = Some(flow.clone());
        }
        util::open_verify_url(&dc.verification_uri);
        let app = self.clone();
        let device = dc.device_code.clone();
        let every = Duration::from_secs(dc.interval);
        let deadline = Instant::now() + Duration::from_secs(dc.expires_in);
        std::thread::spawn(move || app.poll_login(flow, device, every, deadline));
        Ok(())
    }

    pub fn cancel_login(&self) {
        let mut a = self.auth.lock().unwrap();
        if let Some(f) = &a.flow {
            f.cancel.store(true, Ordering::SeqCst);
        }
        a.flow = None;
    }

    fn flow_fail(&self, f: &Arc<Flow>, code: &str, msg: &str) {
        let a = self.auth.lock().unwrap();
        if let Some(cur) = &a.flow {
            if Arc::ptr_eq(cur, f) {
                let mut st = f.st.lock().unwrap();
                st.state = "error".into();
                st.err_code = code.to_string();
                st.err = msg.to_string();
            }
        }
    }

    /// Sleep up to `d`, waking early if the flow was cancelled. Returns true when cancelled.
    fn nap(f: &Arc<Flow>, d: Duration) -> bool {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if f.cancel.load(Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        f.cancel.load(Ordering::SeqCst)
    }

    fn poll_login(self: Arc<Self>, f: Arc<Flow>, device: String, mut every: Duration, deadline: Instant) {
        loop {
            if Self::nap(&f, every) {
                return;
            }
            if Instant::now() > deadline {
                self.flow_fail(&f, "expired_code", "The sign-in code expired. Start again.");
                return;
            }
            let r = match post_form(
                &format!("{}/token", LOGIN),
                &[
                    ("client_id", MS_CLIENT_ID),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("device_code", device.as_str()),
                ],
            ) {
                Ok(r) => r,
                Err(_) => continue, // brief network trouble: keep trying until the code expires
            };
            let tok: TokenReply = parse(&r.body);
            match tok.error.as_str() {
                "" => {}
                "authorization_pending" => continue,
                "slow_down" => {
                    every += Duration::from_secs(5);
                    continue;
                }
                "authorization_declined" => {
                    self.flow_fail(&f, "cancelled", "Sign-in was cancelled.");
                    return;
                }
                "expired_token" => {
                    self.flow_fail(&f, "expired_code", "The sign-in code expired. Start again.");
                    return;
                }
                _ => {
                    let why = util::first_non_empty(&[&tok.error_description, &tok.error]);
                    self.flow_fail(&f, "failed", &format!("Microsoft sign-in failed: {}", why));
                    return;
                }
            }
            if tok.access_token.is_empty() {
                continue;
            }
            {
                let a = self.auth.lock().unwrap();
                if let Some(cur) = &a.flow {
                    if Arc::ptr_eq(cur, &f) {
                        f.st.lock().unwrap().state = "finishing".into();
                    }
                }
            }
            match complete_login(&tok.access_token, &tok.refresh_token) {
                Err(e) => {
                    self.flow_fail(&f, &e.code, &e.msg);
                    return;
                }
                Ok(acct) => {
                    self.set_account(Some(acct));
                    let mut a = self.auth.lock().unwrap();
                    if let Some(cur) = &a.flow {
                        if Arc::ptr_eq(cur, &f) {
                            a.flow = None;
                        }
                    }
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acct(name: &str, uuid: &str) -> Account {
        Account {
            name: name.into(),
            uuid: uuid.into(),
            refresh: format!("refresh-{}", uuid),
            mc_token: "t".into(),
            mc_expires: unix_now() + 3600,
            skin_url: String::new(),
        }
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-auth-test-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn signing_in_to_a_second_account_keeps_the_first() {
        let root = temp_root("keep");
        let app = App::new(root.clone());
        app.set_account(Some(acct("Alex", "a1")));
        app.set_account(Some(acct("Steve", "s2")));
        let st = app.auth_state();
        assert_eq!(st.uuid, "s2");
        assert_eq!(st.saved.len(), 1);
        assert_eq!(st.saved[0].uuid, "a1");
        // renewing the active account changes nothing about the list
        app.set_account(Some(acct("Steve", "s2")));
        assert_eq!(app.auth_state().saved.len(), 1);
        // the list survives a restart
        let again = read_saved(&root);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].name, "Alex");
        assert_eq!(read_account(&root).unwrap().uuid, "s2");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn switching_back_swaps_the_two_and_remove_forgets() {
        let root = temp_root("swap");
        let app = App::new(root.clone());
        app.set_account(Some(acct("Alex", "a1")));
        app.set_account(Some(acct("Steve", "s2")));
        // what switch_account does once Microsoft accepted the saved account
        app.set_account(Some(acct("Alex", "a1")));
        let st = app.auth_state();
        assert_eq!(st.uuid, "a1");
        assert_eq!(st.saved.len(), 1);
        assert_eq!(st.saved[0].uuid, "s2");
        app.remove_saved("s2");
        assert!(app.auth_state().saved.is_empty());
        assert!(read_saved(&root).is_empty());
        assert!(!root.join("accounts.json").exists());
        // signing out forgets only the active account
        app.set_account(Some(acct("Steve", "s2")));
        app.set_account(None);
        let st = app.auth_state();
        assert!(!st.signed_in);
        assert_eq!(st.saved.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }
}

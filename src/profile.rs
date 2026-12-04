//! The player's Minecraft profile: skin, cape and name, through Mojang's services API.

use std::path::Path;

use serde::Deserialize;

use crate::app::App;
use crate::auth::{self, MC};
use crate::http::Resp;
use crate::util::{self, Error, Result};

#[derive(Clone, Debug, Default)]
pub struct SkinInfo {
    pub url: String,
    pub variant: String, // classic | slim
}

#[derive(Clone, Debug, Default)]
pub struct CapeInfo {
    pub id: String,
    pub alias: String,
    pub url: String,
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub skin: Option<SkinInfo>,
    pub capes: Vec<CapeInfo>,
    pub can_change_name: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct McSkin {
    state: String,
    url: String,
    variant: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct McCape {
    id: String,
    state: String,
    url: String,
    alias: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct McProfile {
    id: String,
    name: String,
    skins: Vec<McSkin>,
    capes: Vec<McCape>,
}

/// Only Mojang's texture server is ever contacted. Returns the cleaned https URL, or "" if refused.
pub fn texture_url(raw: &str) -> String {
    let rest = raw.strip_prefix("http://").or_else(|| raw.strip_prefix("https://")).unwrap_or("");
    let path = match rest.strip_prefix("textures.minecraft.net") {
        Some(p) => p,
        None => return String::new(),
    };
    let hash = match path.strip_prefix("/texture/") {
        Some(h) => h,
        None => return String::new(),
    };
    if hash.len() < 16 || hash.len() > 128 || !hash.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')) {
        return String::new();
    }
    format!("https://textures.minecraft.net/texture/{}", hash)
}

fn mc_fail(st: u16, what: &str) -> Error {
    match st {
        429 => Error::new("Mojang says you're doing that too often. Wait a minute and try again."),
        401 => Error::new("Mojang didn't accept the sign-in. Sign out and back in."),
        _ => Error::new(format!("{} (Mojang answered HTTP {}).", what, st)),
    }
}

impl App {
    /// One request to the Minecraft services API with a fresh token.
    fn mc_call(&self, method: &str, path: &str, body: Option<&[u8]>, ctype: &str) -> Result<Resp> {
        let acct = self.fresh_account()?;
        let bearer = format!("Bearer {}", acct.mc_token);
        let mut headers: Vec<(&str, &str)> = vec![("Authorization", bearer.as_str()), ("Accept", "application/json")];
        if !ctype.is_empty() {
            headers.push(("Content-Type", ctype));
        }
        auth::send(method, &format!("{}{}", MC, path), &headers, body)
    }

    pub fn profile(&self) -> Result<Profile> {
        let r = self.mc_call("GET", "/minecraft/profile", None, "")?;
        if r.status != 200 {
            return Err(mc_fail(r.status, "Could not load your Minecraft profile"));
        }
        let p: McProfile = serde_json::from_slice(&r.body).unwrap_or_default();
        let mut out = Profile { id: p.id, name: p.name, can_change_name: true, ..Default::default() };
        for s in &p.skins {
            if s.state == "ACTIVE" {
                out.skin = Some(SkinInfo { url: texture_url(&s.url), variant: s.variant.to_lowercase() });
            }
        }
        for c in &p.capes {
            out.capes.push(CapeInfo {
                id: c.id.clone(),
                alias: c.alias.clone(),
                url: texture_url(&c.url),
                active: c.state == "ACTIVE",
            });
        }
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Nc {
            #[serde(rename = "nameChangeAllowed")]
            allowed: bool,
        }
        if let Ok(r2) = self.mc_call("GET", "/minecraft/profile/namechange", None, "") {
            if r2.status == 200 {
                let nc: Nc = serde_json::from_slice(&r2.body).unwrap_or_default();
                out.can_change_name = nc.allowed;
            }
        }
        Ok(out)
    }

    pub fn upload_skin(&self, path: &Path, slim: bool) -> Result<()> {
        let data = std::fs::read(path)?;
        // PNG header: 8 byte signature, then IHDR with big-endian width and height
        let ok = data.len() >= 24
            && data.len() <= 24 * 1024
            && &data[..8] == b"\x89PNG\r\n\x1a\n"
            && u32::from_be_bytes([data[16], data[17], data[18], data[19]]) == 64
            && matches!(u32::from_be_bytes([data[20], data[21], data[22], data[23]]), 64 | 32);
        if !ok {
            return Err(Error::new("Skins must be PNG images, 64×64 (or 64×32) pixels and under 24 KB."));
        }
        let variant = if slim { "slim" } else { "classic" };
        let boundary = format!("----blitz{}", util::rand_hex(12));
        let mut body: Vec<u8> = Vec::new();
        body.extend_from_slice(
            format!("--{}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{}\r\n", boundary, variant)
                .as_bytes(),
        );
        body.extend_from_slice(
            format!(
                "--{}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\n",
                boundary
            )
            .as_bytes(),
        );
        body.extend_from_slice(&data);
        body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
        let ct = format!("multipart/form-data; boundary={}", boundary);
        let r = self.mc_call("POST", "/minecraft/profile/skins", Some(&body), &ct)?;
        if r.status != 200 {
            return Err(mc_fail(r.status, "Mojang rejected that skin"));
        }
        Ok(())
    }

    fn simple_op(&self, method: &str, path: &str, body: Option<Vec<u8>>, what: &str) -> Result<()> {
        let ct = if body.is_some() { "application/json" } else { "" };
        let r = self.mc_call(method, path, body.as_deref(), ct)?;
        if r.status != 200 && r.status != 204 {
            return Err(mc_fail(r.status, what));
        }
        Ok(())
    }

    pub fn reset_skin(&self) -> Result<()> {
        self.simple_op("DELETE", "/minecraft/profile/skins/active", None, "Could not reset your skin")
    }

    pub fn set_cape(&self, cape_id: &str) -> Result<()> {
        if !util::valid_cape_id(cape_id) {
            return Err(Error::new("bad cape"));
        }
        let b = serde_json::to_vec(&serde_json::json!({ "capeId": cape_id }))?;
        self.simple_op("PUT", "/minecraft/profile/capes/active", Some(b), "Could not change your cape")
    }

    pub fn hide_cape(&self) -> Result<()> {
        self.simple_op("DELETE", "/minecraft/profile/capes/active", None, "Could not hide your cape")
    }

    /// Returns (available, reason).
    pub fn name_available(&self, name: &str) -> Result<(bool, String)> {
        if !util::valid_player_name(name) {
            return Ok((false, "Names are 3–16 letters, numbers or underscores.".into()));
        }
        let r = self.mc_call("GET", &format!("/minecraft/profile/name/{}/available", util::url_encode(name)), None, "")?;
        if r.status != 200 {
            return Err(mc_fail(r.status, "Could not check that name"));
        }
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Res {
            status: String,
        }
        let res: Res = serde_json::from_slice(&r.body).unwrap_or_default();
        Ok(match res.status.as_str() {
            "AVAILABLE" => (true, String::new()),
            "DUPLICATE" => (false, "That name is taken.".into()),
            _ => (false, "That name isn't allowed.".into()),
        })
    }

    pub fn change_name(&self, name: &str) -> Result<()> {
        if !util::valid_player_name(name) {
            return Err(Error::new("Names are 3–16 letters, numbers or underscores."));
        }
        if self.game_active() {
            return Err(Error::new("Close the game before changing your name."));
        }
        let r = self.mc_call("PUT", &format!("/minecraft/profile/name/{}", util::url_encode(name)), None, "")?;
        match r.status {
            200 => {}
            400 => return Err(Error::new("Minecraft says that name isn't valid.")),
            403 => {
                return Err(Error::new("That name is taken, not allowed, or you changed your name too recently (Minecraft allows one change every 30 days)."))
            }
            st => return Err(mc_fail(st, "Could not change your name")),
        }
        let p: McProfile = serde_json::from_slice(&r.body).unwrap_or_default();
        if let Some(mut cur) = self.account() {
            if !p.name.is_empty() {
                cur.name = p.name;
                self.set_account(Some(cur));
            }
        }
        Ok(())
    }

    /// Fetch a skin or cape image from Mojang's texture server (nothing else is ever fetched).
    pub fn fetch_texture(&self, url: &str) -> Result<Vec<u8>> {
        let u = texture_url(url);
        if u.is_empty() {
            return Err(Error::new("not a Minecraft texture"));
        }
        let b = crate::http::get_limited(&u, 1 << 20)?;
        if b.len() < 8 || &b[1..4] != b"PNG" {
            return Err(Error::new("Mojang's texture server did not return an image."));
        }
        Ok(b)
    }

    /// Mod icons (Modrinth's and CurseForge's CDNs only) and Mojang textures.
    pub fn fetch_remote(&self, key: &str) -> Result<Vec<u8>> {
        if let Some(u) = key.strip_prefix("tex:") {
            return self.fetch_texture(u);
        }
        match util::https_host(key) {
            Some("cdn.modrinth.com") | Some("media.forgecdn.net") => crate::http::get_limited(key, 3 << 20),
            _ => Err(Error::new("blocked")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textures() {
        let h = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            texture_url(&format!("http://textures.minecraft.net/texture/{}", h)),
            format!("https://textures.minecraft.net/texture/{}", h)
        );
        assert_eq!(texture_url("http://evil.com/texture/0123456789abcdef"), "");
        assert_eq!(texture_url("http://textures.minecraft.net.evil.com/texture/0123456789abcdef"), "");
    }
}

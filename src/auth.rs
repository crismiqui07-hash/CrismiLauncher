//! Connexion au compte Microsoft.
//! Chaîne : Microsoft (device code) → Xbox Live → XSTS → services Minecraft.

#[cfg(feature = "dev-tools")]
use crate::cache::sha1_bytes;
use anyhow::{anyhow, bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

/// Identifiant d'application officiel de CrismiLauncher, approuvé par Mojang.
/// Peut être remplacé à la compilation avec la variable CRISMILAUNCHER_AZURE_CLIENT_ID.
pub const BUILTIN_CLIENT_ID: &str = match option_env!("CRISMILAUNCHER_AZURE_CLIENT_ID") {
    Some(v) => v,
    None => "ea7cb9bf-1778-4cb2-aa12-de943a644322",
};

const TENANT: &str = "consumers";
const SCOPE: &str = "XboxLive.signin offline_access";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// Compte sauvegardé sur le disque. Seul le jeton de rafraîchissement est conservé.
#[derive(Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub uuid: String,
    pub refresh_token: String,
    /// Jeton Minecraft mis en cache et son échéance (secondes Unix)
    #[serde(default)]
    pub mc_token: String,
    #[serde(default)]
    pub mc_expires: u64,
}

/// Session obtenue auprès de Minecraft, valable quelques heures.
pub struct Session {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub expires_at: u64,
}

/// Identité transmise au jeu au lancement.
pub struct Auth {
    pub name: String,
    pub uuid: String,
    pub token: String,
    pub user_type: &'static str,
}

impl Auth {
    /// Identité hors ligne : uniquement dans les builds de développement.
    #[cfg(feature = "dev-tools")]
    pub fn offline(name: &str) -> Self {
        let h = sha1_bytes(format!("OfflinePlayer:{name}").as_bytes());
        Self { name: name.into(), uuid: dashed(&h), token: "0".into(), user_type: "legacy" }
    }

    pub fn from_session(s: Session) -> Self {
        Self { name: s.name, uuid: s.uuid, token: s.access_token, user_type: "msa" }
    }
}

#[cfg(feature = "dev-tools")]
fn dashed(h: &str) -> String {
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

pub fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent("crismilauncher/0.1")
        .timeout(Duration::from_secs(30))
        .build()?)
}

fn token_url() -> String {
    format!("https://login.microsoftonline.com/{TENANT}/oauth2/v2.0/token")
}

#[derive(Deserialize)]
struct DeviceCodeResp {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Deserialize)]
struct TokenResp {
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxAuth {
    token: String,
    display_claims: DisplayClaims,
}

#[derive(Deserialize)]
struct DisplayClaims {
    xui: Vec<Xui>,
}

#[derive(Deserialize)]
struct Xui {
    uhs: String,
}

#[derive(Deserialize)]
struct McLogin {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

#[derive(Deserialize)]
struct Profile {
    id: String,
    name: String,
}

/// Connexion interactive : affiche une URL et un code à saisir dans le navigateur.
pub async fn login(http: &reqwest::Client, cid: &str) -> Result<Account> {
    let dc: DeviceCodeResp = http
        .post(format!("https://login.microsoftonline.com/{TENANT}/oauth2/v2.0/devicecode"))
        .form(&[("client_id", cid), ("scope", SCOPE)])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    println!("Ouvre {} et entre le code : {}", dc.verification_uri, dc.user_code);

    let deadline = Instant::now() + Duration::from_secs(dc.expires_in);
    let mut wait = dc.interval.max(1);
    let tokens = loop {
        if Instant::now() >= deadline {
            bail!("le code a expiré, relance la connexion");
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;

        let resp: TokenResp = http
            .post(token_url())
            .form(&[
                ("grant_type", DEVICE_GRANT),
                ("client_id", cid),
                ("device_code", dc.device_code.as_str()),
            ])
            .send()
            .await?
            .json()
            .await?;

        let err = resp.error.clone();
        match err.as_deref() {
            None => break resp,
            Some("authorization_pending") => {}
            Some("slow_down") => wait += 5,
            Some(other) => bail!(
                "connexion refusée ({other}) : {}",
                resp.error_description.clone().unwrap_or_default()
            ),
        }
    };

    let ms_access = tokens.access_token.context("réponse Microsoft sans jeton d'accès")?;
    let ms_refresh = tokens
        .refresh_token
        .context("réponse Microsoft sans jeton de rafraîchissement")?;
    let session = minecraft_login(http, &ms_access).await?;
    Ok(Account {
        name: session.name,
        uuid: session.uuid,
        refresh_token: ms_refresh,
        mc_token: session.access_token,
        mc_expires: session.expires_at,
    })
}

/// Renouvelle la session à partir du compte sauvegardé. Le jeton de rafraîchissement peut changer.
pub async fn refresh_session(
    http: &reqwest::Client,
    acc: &Account,
    path: &Path,
    cid: &str,
) -> Result<Session> {
    let resp: TokenResp = http
        .post(token_url())
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", cid),
            ("refresh_token", acc.refresh_token.as_str()),
            ("scope", SCOPE),
        ])
        .send()
        .await?
        .json()
        .await?;

    let ms_access = resp
        .access_token
        .ok_or_else(|| anyhow!("session expirée : reconnecte-toi avec « crismilauncher login »"))?;

    let new_refresh = resp.refresh_token.unwrap_or_else(|| acc.refresh_token.clone());
    let session = minecraft_login(http, &ms_access).await?;
    save_account(
        path,
        &Account {
            name: session.name.clone(),
            uuid: session.uuid.clone(),
            refresh_token: new_refresh,
            mc_token: session.access_token.clone(),
            mc_expires: session.expires_at,
        },
    )?;
    Ok(session)
}

/// Xbox Live → XSTS → Minecraft, puis vérification de la licence et du profil.
async fn minecraft_login(http: &reqwest::Client, ms_access: &str) -> Result<Session> {
    let xbl: XboxAuth = xbox_post(
        http,
        "https://user.auth.xboxlive.com/user/authenticate",
        &json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }),
    )
    .await?;

    let xsts: XboxAuth = xbox_post(
        http,
        "https://xsts.auth.xboxlive.com/xsts/authorize",
        &json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl.token.clone()] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }),
    )
    .await?;

    let uhs = &xsts
        .display_claims
        .xui
        .first()
        .context("réponse Xbox sans identifiant utilisateur")?
        .uhs;
    let resp = http
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&json!({ "identityToken": format!("XBL3.0 x={uhs};{}", xsts.token) }))
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        // Le corps de la réponse indique la raison exacte. Il ne contient aucun jeton.
        let body: String = resp.text().await.unwrap_or_default().chars().take(300).collect();
        bail!(
            "Minecraft Services a refusé la connexion (403) pour l'identifiant {BUILTIN_CLIENT_ID}. \
             Réponse : {body}. \
             Si la réponse parle d'application non autorisée, l'approbation n'a pas encore été propagée \
             ou ne concerne pas cet identifiant."
        );
    }
    let mc: McLogin = resp.error_for_status()?.json().await?;

    let store: Value = http
        .get("https://api.minecraftservices.com/entitlements/mcstore")
        .bearer_auth(&mc.access_token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if !owns_minecraft(&store) {
        bail!("ce compte Microsoft ne possède pas Minecraft Java Edition");
    }

    let profile: Profile = http
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&mc.access_token)
        .send()
        .await?
        .error_for_status()
        .context("ce compte n'a pas encore de profil Minecraft : lance le jeu une fois avec le launcher officiel")?
        .json()
        .await?;

    let expires_at = now_secs() + if mc.expires_in == 0 { 86_000 } else { mc.expires_in };
    Ok(Session { name: profile.name, uuid: profile.id, access_token: mc.access_token, expires_at })
}

async fn xbox_post<T: DeserializeOwned>(http: &reqwest::Client, url: &str, body: &Value) -> Result<T> {
    let resp = http.post(url).header("Accept", "application/json").json(body).send().await?;
    let status = resp.status();
    let value: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        match value.get("XErr").and_then(Value::as_u64) {
            Some(code) => bail!("{}", xbox_error(code)),
            None => bail!("{url} a répondu {status}"),
        }
    }
    Ok(serde_json::from_value(value)?)
}

fn xbox_error(code: u64) -> String {
    match code {
        2148916233 => "ce compte Microsoft n'a pas de profil Xbox : crée-le sur xbox.com puis réessaie".into(),
        2148916235 => "Xbox Live n'est pas disponible dans ton pays".into(),
        2148916238 => "compte enfant : un adulte doit l'ajouter à un groupe familial".into(),
        other => format!("erreur Xbox {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn propriete_java_exigee() {
        let owned = serde_json::json!({"items":[{"name":"game_minecraft"}]});
        let other = serde_json::json!({"items":[{"name":"minecraft_dungeons"}]});
        let empty = serde_json::json!({"items":[]});
        assert!(owns_minecraft(&owned));
        assert!(!owns_minecraft(&other));
        assert!(!owns_minecraft(&empty));
        assert!(!owns_minecraft(&serde_json::json!({})));
    }

    #[test]
    fn session_en_cache_expiree_refusee() {
        let acc = |expires| Account {
            name: "p".into(),
            uuid: "u".into(),
            refresh_token: "r".into(),
            mc_token: "t".into(),
            mc_expires: expires,
        };
        assert!(cached_session(&acc(now_secs() + 86_400)).is_some());
        assert!(cached_session(&acc(now_secs() + 60)).is_none());
        assert!(cached_session(&acc(0)).is_none());
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Session encore valable : aucun aller-retour réseau au lancement.
pub fn cached_session(acc: &Account) -> Option<Session> {
    if acc.mc_token.is_empty() || now_secs() + 900 >= acc.mc_expires {
        return None;
    }
    Some(Session {
        name: acc.name.clone(),
        uuid: acc.uuid.clone(),
        access_token: acc.mc_token.clone(),
        expires_at: acc.mc_expires,
    })
}

/// Vérifie la propriété de Minecraft Java Edition dans la liste des entitlements.
pub fn owns_minecraft(store: &Value) -> bool {
    store["items"].as_array().map_or(false, |items| {
        items
            .iter()
            .any(|i| matches!(i["name"].as_str(), Some("game_minecraft") | Some("product_minecraft")))
    })
}

pub fn load_account(path: &Path) -> Result<Option<Account>> {
    if !path.exists() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&std::fs::read(path)?)?))
}

pub fn save_account(path: &Path, acc: &Account) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(acc)?)?;
    // Droits 600 : seulement sous Unix (sous Windows, le dossier utilisateur est déjà privé)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn delete_account(path: &Path) -> Result<()> {
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

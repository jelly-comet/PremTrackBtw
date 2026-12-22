//! Asking CS2's Game Coordinator for a match's details, including the demo's
//! download link. This needs a logged-in Steam account that "plays" CS2 for
//! the duration of the request.

use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use steam_vent::auth::{
    AuthConfirmationHandler, ConsoleAuthConfirmationHandler, DeviceConfirmationHandler,
    FileGuardDataStore, UserProvidedAuthConfirmationHandler,
};
use steam_vent::{Connection, ConnectionTrait, GameCoordinator, ServerList};
use steam_vent_proto::csgo::GCHandshake;
use steam_vent_proto::csgo::gcsdk_gcmessages::CMsgClientHello;
use steam_vent_proto::csgo::cstrike15_gcmessages::{
    CDataGCCStrike15_v2_MatchInfo, CMsgGCCStrike15_v2_MatchList,
    CMsgGCCStrike15_v2_MatchListRequestFullGameInfo, CMsgGCCStrike15_v2_MatchListRequestRecentUserGames,
};

use crate::config::write_private;
use crate::sharecode::ShareCode;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The Game Coordinator can take a while to answer the first hello.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);

pub use steam_vent_proto::csgo::cstrike15_gcmessages::CDataGCCStrike15_v2_MatchInfo as MatchInfo;

/// Where login data lives: the refresh token from the last login, and
/// Steam Guard's machine token.
pub struct LoginFiles {
    pub token: PathBuf,
    pub guard: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct SavedLogin {
    account_name: String,
    token: String,
}

pub struct GcClient {
    // Kept alive: dropping the connection ends the session.
    _connection: Connection,
    gc: GameCoordinator,
}

impl GcClient {
    /// Log in (with the saved token, else by asking for the password) and
    /// start a CS2 Game Coordinator session. `client_version` is the
    /// installed CS2's `ClientVersion` (from `steam.inf`), sent in the hello.
    pub async fn connect(
        account: &str,
        files: &LoginFiles,
        client_version: Option<u32>,
        ask_password: impl FnOnce() -> Result<String>,
    ) -> Result<Self> {
        let servers = ServerList::discover().await.context("finding Steam servers")?;
        let mut connection = None;
        if let Some(token) = saved_token(&files.token, account) {
            match Connection::access(&servers, account, &token).await {
                Ok(c) => connection = Some(c),
                Err(e) => eprintln!("Saved Steam login no longer works ({e}); logging in again."),
            }
        }
        let connection = match connection {
            Some(c) => c,
            None => {
                let password = ask_password()?;
                eprintln!(
                    "Logging in as {account}. Approve it in the Steam mobile app, or type the \
                     Steam Guard code when asked."
                );
                let confirm = ConsoleAuthConfirmationHandler::default().or(DeviceConfirmationHandler);
                log_in_with(&servers, account, &password, files, confirm).await?
            }
        };
        let handshake = GCHandshake {
            hello: CMsgClientHello { version: client_version, ..Default::default() },
        };
        let (gc, _welcome) = tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            connection.game_coordinator(&handshake),
        )
        .await
        .context(
            "CS2's Game Coordinator didn't answer within a minute; \
             rerun with RUST_LOG=steam_vent=debug to see what Steam sends",
        )?
        .context("connecting to CS2's Game Coordinator")?;
        Ok(Self { _connection: connection, gc })
    }

    /// Full details of one match, including the replay URL.
    pub async fn match_info(&self, code: &ShareCode) -> Result<CDataGCCStrike15_v2_MatchInfo> {
        let mut replies = pin!(self.gc.on::<CMsgGCCStrike15_v2_MatchList>());
        self.gc
            .send(CMsgGCCStrike15_v2_MatchListRequestFullGameInfo {
                matchid: Some(code.match_id),
                outcomeid: Some(code.outcome_id),
                token: Some(u32::from(code.token)),
                ..Default::default()
            })
            .await
            .context("asking the Game Coordinator for the match")?;
        let wait = async {
            while let Some(reply) = replies.next().await {
                let list = reply.context("reading the Game Coordinator's answer")?;
                if let Some(info) = list.matches.into_iter().find(|m| m.matchid == Some(code.match_id)) {
                    return Ok(info);
                }
            }
            bail!("the Game Coordinator closed the connection")
        };
        tokio::time::timeout(REQUEST_TIMEOUT, wait)
            .await
            .context("no answer from the Game Coordinator; the match may be too old")?
    }
}

impl GcClient {
    /// The account's recent matches, as listed in CS2's "Your Matches" tab,
    /// with replay URLs for those whose demos Valve still keeps.
    pub async fn recent_matches(&self, steam_id: u64) -> Result<Vec<CDataGCCStrike15_v2_MatchInfo>> {
        // The Game Coordinator identifies accounts by the low 32 bits.
        let account_id = (steam_id & 0xffff_ffff) as u32;
        let mut replies = pin!(self.gc.on::<CMsgGCCStrike15_v2_MatchList>());
        self.gc
            .send(CMsgGCCStrike15_v2_MatchListRequestRecentUserGames {
                accountid: Some(account_id),
                ..Default::default()
            })
            .await
            .context("asking the Game Coordinator for your recent matches")?;
        let wait = async {
            while let Some(reply) = replies.next().await {
                let list = reply.context("reading the Game Coordinator's answer")?;
                if list.accountid.is_none_or(|id| id == account_id) {
                    return Ok(list.matches);
                }
            }
            bail!("the Game Coordinator closed the connection")
        };
        tokio::time::timeout(REQUEST_TIMEOUT, wait)
            .await
            .context("the Game Coordinator didn't send your recent matches")?
    }
}

/// Log in with a password, confirm it as Steam asks, and save the login
/// token for later runs.
async fn log_in_with(
    servers: &ServerList,
    account: &str,
    password: &str,
    files: &LoginFiles,
    confirm: impl AuthConfirmationHandler + Send + Sync,
) -> Result<Connection> {
    let connection =
        Connection::login(servers, account, password, FileGuardDataStore::new(files.guard.clone()), confirm)
            .await
            .context("logging in to Steam")?;
    restrict_to_owner(&files.guard);
    if let Some(token) = connection.access_token() {
        let saved = SavedLogin { account_name: account.into(), token: token.into() };
        write_private(&files.token, &serde_json::to_vec(&saved)?)?;
    }
    Ok(connection)
}

/// How Steam wants a login confirmed with a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeWanted {
    /// The code from the Steam Guard mobile app (which can also approve the login itself).
    App,
    /// The code Steam emailed to the account.
    Email,
}

/// Where a Steam Guard code typed into the app goes.
#[derive(Clone)]
pub struct CodeSender(tokio::sync::mpsc::UnboundedSender<String>);

impl CodeSender {
    /// Send the code. False if the login is no longer waiting for one.
    pub fn send(&self, code: &str) -> bool {
        self.0.send(code.trim().to_string()).is_ok()
    }
}

/// The other end of a [`CodeSender`], for [`log_in`].
pub struct CodeReceiver(tokio::sync::mpsc::UnboundedReceiver<String>);

pub fn code_channel() -> (CodeSender, CodeReceiver) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (CodeSender(tx), CodeReceiver(rx))
}

/// Codes from the channel as the lines steam-vent reads; the channel closing
/// is the end of input, which cancels the login.
struct CodeLines {
    codes: CodeReceiver,
    line: Vec<u8>,
}

impl tokio::io::AsyncRead for CodeLines {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        out: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        use std::task::Poll;
        if self.line.is_empty() {
            match self.codes.0.poll_recv(cx) {
                Poll::Ready(Some(code)) => self.line = format!("{code}\n").into_bytes(),
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
        let n = out.remaining().min(self.line.len());
        out.put_slice(&self.line[..n]);
        self.line.drain(..n);
        Poll::Ready(Ok(()))
    }
}

/// What steam-vent writes when it asks for a code ("device code: …",
/// "email: …"), turned into a call to `wanted`.
struct CodePrompt<F>(F);

impl<F: Fn(CodeWanted) + Unpin> tokio::io::AsyncWrite for CodePrompt<F> {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        text: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let kind = if text.starts_with(b"email") { CodeWanted::Email } else { CodeWanted::App };
        (self.0)(kind);
        std::task::Poll::Ready(Ok(text.len()))
    }

    fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

/// Log in to Steam as `account` and save the login token, so fetching works
/// without the password for about 200 days. For the app: blocks until the
/// login is done. Steam may want it confirmed: approved in the Steam Guard
/// mobile app, or with a code, in which case `wanted` is called and the code
/// is read from `codes`. Dropping the [`CodeSender`] cancels the login.
pub fn log_in(
    account: &str,
    password: &str,
    files: &LoginFiles,
    codes: CodeReceiver,
    wanted: impl Fn(CodeWanted) + Send + Sync + Unpin + 'static,
) -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let servers = ServerList::discover().await.context("finding Steam servers")?;
        let typed = UserProvidedAuthConfirmationHandler::new(CodeLines { codes, line: Vec::new() }, CodePrompt(wanted));
        let confirm = typed.or(DeviceConfirmationHandler);
        // Logged in and saved; the session itself isn't needed.
        log_in_with(&servers, account, password, files, confirm).await.map(drop)
    })
}

/// The login saved by the last password login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedLoginInfo {
    pub account_name: String,
    /// When the token stops working, in Unix seconds, if it says.
    pub expires: Option<i64>,
    /// The account's SteamID64, if the token says.
    pub steam_id: Option<u64>,
}

pub fn saved_login(files: &LoginFiles) -> Option<SavedLoginInfo> {
    let saved: SavedLogin = serde_json::from_slice(&std::fs::read(&files.token).ok()?).ok()?;
    let claims = token_claims(&saved.token).unwrap_or_default();
    Some(SavedLoginInfo {
        account_name: saved.account_name,
        expires: claims["exp"].as_i64(),
        steam_id: claims["sub"].as_str().and_then(|id| id.parse().ok()),
    })
}

/// Forget the saved login: the next fetch needs the password again.
pub fn log_out(files: &LoginFiles) -> Result<()> {
    match std::fs::remove_file(&files.token) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("deleting {}", files.token.display()))
        }
        _ => Ok(()),
    }
}

/// What a JSON web token says, without checking its signature: `exp` is when
/// it expires, `sub` the SteamID64 it is for.
fn token_claims(token: &str) -> Option<serde_json::Value> {
    use base64::Engine;
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
    serde_json::from_slice(&payload).ok()
}

/// steam-vent writes the Steam Guard file with default permissions; make it
/// readable only by the current user.
fn restrict_to_owner(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.exists()
            && let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        {
            eprintln!("warning: couldn't restrict {}: {e}", path.display());
        }
    }
}

fn saved_token(path: &Path, account: &str) -> Option<String> {
    let saved: SavedLogin = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (saved.account_name == account).then_some(saved.token)
}

/// The demo download link Valve keeps in the last round's stats.
pub fn replay_url(info: &CDataGCCStrike15_v2_MatchInfo) -> Option<String> {
    info.roundstatsall
        .iter()
        .rev()
        .find_map(|r| r.map.clone().filter(|m| m.starts_with("http")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_tokens_expiry() {
        // {"alg":"none"} . {"sub":"1","exp":1798761600} . no signature
        let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxIiwiZXhwIjoxNzk4NzYxNjAwfQ.";
        assert_eq!(token_claims(token).unwrap()["exp"], 1798761600);
        assert_eq!(token_claims("not a token"), None);
    }

    #[test]
    fn saved_login_and_log_out() {
        let dir = std::env::temp_dir().join(format!("cs2-login-{}", std::process::id()));
        let files = LoginFiles { token: dir.join("steam-login.json"), guard: dir.join("steam-guard.json") };
        assert_eq!(saved_login(&files), None);
        let saved = SavedLogin { account_name: "me".into(), token: "x.eyJleHAiOjEwfQ.y".into() };
        write_private(&files.token, &serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(saved_login(&files), Some(SavedLoginInfo { account_name: "me".into(), expires: Some(10), steam_id: None }));
        // {"exp":10,"sub":"76561198000000001"}
        let saved = SavedLogin { account_name: "me".into(), token: "x.eyJleHAiOjEwLCJzdWIiOiI3NjU2MTE5ODAwMDAwMDAwMSJ9.y".into() };
        write_private(&files.token, &serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(saved_login(&files).unwrap().steam_id, Some(76561198000000001));
        log_out(&files).unwrap();
        log_out(&files).unwrap();
        assert_eq!(saved_login(&files), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn typed_codes_become_lines_and_closing_ends_them() {
        use tokio::io::AsyncBufReadExt;
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let (tx, rx) = code_channel();
        assert!(tx.send(" 12345 "));
        drop(tx);
        let mut lines = tokio::io::BufReader::new(CodeLines { codes: rx, line: Vec::new() });
        let mut line = String::new();
        runtime.block_on(lines.read_line(&mut line)).unwrap();
        assert_eq!(line, "12345\n");
        line.clear();
        assert_eq!(runtime.block_on(lines.read_line(&mut line)).unwrap(), 0, "closed: end of input");
    }
}

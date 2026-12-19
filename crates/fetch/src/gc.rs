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
    FileGuardDataStore,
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
                let c = Connection::login(
                    &servers,
                    account,
                    &password,
                    FileGuardDataStore::new(files.guard.clone()),
                    ConsoleAuthConfirmationHandler::default().or(DeviceConfirmationHandler),
                )
                .await
                .context("logging in to Steam")?;
                restrict_to_owner(&files.guard);
                if let Some(token) = c.access_token() {
                    let saved = SavedLogin { account_name: account.into(), token: token.into() };
                    write_private(&files.token, &serde_json::to_vec(&saved)?)?;
                }
                c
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

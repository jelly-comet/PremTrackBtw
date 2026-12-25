//! Which Steam account is meant, and whose matches the app shows.

use anyhow::{Context as _, Result};
use cs2_cli::local;

/// The login name of the account `typed`, which is that name or a SteamID64
/// of one of `accounts`. Steam logs in by name only, so a SteamID64 that
/// isn't among them stays as it is.
pub fn name_of(typed: &str, accounts: &[(u64, String)]) -> String {
    let known = accounts.iter().find(|(id, _)| id.to_string() == typed);
    known.map_or(typed, |(_, name)| name).to_string()
}

/// The SteamID64 of the account `typed`, which is that ID or the login name
/// of one of `accounts`; `None` when empty.
pub fn id_of(typed: &str, accounts: &[(u64, String)]) -> Result<Option<u64>> {
    if typed.is_empty() {
        return Ok(None);
    }
    if local::is_steamid64(typed) {
        return Ok(Some(typed.parse()?));
    }
    let known = accounts.iter().find(|(_, name)| name.eq_ignore_ascii_case(typed));
    known.map(|(id, _)| Some(*id)).context(
        "the SteamID64 is a 17-digit number starting with 7656; a login name works for an account Steam remembers on this computer",
    )
}

/// An earlier version showed the player picked in the app, `picked`. Now the
/// app shows your own account: when nothing else says which that is, it is
/// the one picked, written to `fetch.toml` like the SteamID64 under
/// Preferences → Steam. Returns what there is to say about it, if anything.
pub fn carry_over_player(picked: u64) -> Option<String> {
    match local::my_steamid() {
        Some(mine) if mine == picked => None,
        Some(_) => Some(
            "The app now shows your own Steam account: for another one, enter its SteamID64 under Preferences → Steam"
                .into(),
        ),
        None if local::is_steamid64(&picked.to_string()) => local::set_my_steamid(picked)
            .err()
            .map(|e| format!("Couldn't keep the account picked before: {e:#}. Enter its SteamID64 under Preferences → Steam")),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_known_by_its_login_name_or_steamid() {
        let accounts = [(76561198000000001, "me".to_string())];
        assert_eq!(name_of("me", &accounts), "me");
        assert_eq!(name_of("76561198000000001", &accounts), "me");
        assert_eq!(name_of("someone", &accounts), "someone", "typed for the first time");
        assert_eq!(name_of("76561198000000002", &accounts), "76561198000000002", "unknown");

        assert_eq!(id_of("", &accounts).unwrap(), None);
        assert_eq!(id_of("76561198000000002", &accounts).unwrap(), Some(76561198000000002));
        assert_eq!(id_of("Me", &accounts).unwrap(), Some(76561198000000001));
        assert!(id_of("someone", &accounts).is_err());
    }
}

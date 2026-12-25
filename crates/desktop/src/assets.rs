//! The icons: Lucide's, those the components draw, and the app's own.

use std::borrow::Cow;

pub use gpui_kit::assets::IconName as Lucide;
use gpui_kit::assets::{Assets as Components, icon_assets};
use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, Result, SharedString};

icon_assets!(Chosen, [
    Banknote, Bomb, Calendar, ChartNoAxesCombined, CircleQuestionMark, Cpu, Crosshair, Download, ExternalLink, FileText, FolderOpen, House, Info,
    List, MapPin, Mouse, Pause, Pencil, Play, Plus, RefreshCw, Scale, ScrollText, Settings, ShieldCheck, Sparkles, Target, Trash, Trophy, Undo2,
    UserRound, Zap,
]);

/// The app's own icons, by path.
const OWN: [(&str, &[u8]); 4] = [
    ("app/logo.svg", include_bytes!("../assets/icons/app.svg")),
    ("app/logo-symbolic.svg", include_bytes!("../assets/icons/app-symbolic.svg")),
    ("app/weapons.svg", include_bytes!("../assets/icons/prem-track-weapons-symbolic.svg")),
    ("app/steam.svg", include_bytes!("../assets/icons/prem-track-steam-symbolic.svg")),
];

/// The app's own font, for systems without any that GPUI falls back to: it
/// stops the app when it finds none.
#[cfg(target_os = "linux")]
pub fn add_font(cx: &gpui_kit::App) {
    let fonts = cx.text_system();
    if !fonts.all_font_names().iter().any(|name| name == "Noto Sans") {
        let own: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
        if let Err(e) = fonts.add_fonts(vec![own.into()]) {
            eprintln!("prem-track-desktop: {e:#}");
        }
    }
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, svg)) = OWN.iter().find(|(own, _)| *own == path) {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        match Chosen.load(path)? {
            Some(svg) => Ok(Some(svg)),
            None => Components.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = Components.list(path)?;
        all.extend(Chosen.list(path)?);
        all.extend(OWN.iter().filter(|(own, _)| own.starts_with(path)).map(|(own, _)| SharedString::from(*own)));
        Ok(all)
    }
}

/// One of the app's own icons: "weapons" or "steam", say.
pub fn own(name: &str) -> Icon {
    Icon::empty().path(format!("app/{name}.svg"))
}

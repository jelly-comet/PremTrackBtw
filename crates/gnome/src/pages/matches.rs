//! Matches: every saved match, newest first, filterable by map.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;

use crate::ui::{self, map_name};
use crate::{App, LocalFuture};

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        if s.matches.is_empty() {
            return Ok(ui::status("view-list-symbolic", "No matches yet", "Run <tt>cs2a fetch</tt> or <tt>cs2a import</tt>, then reload."));
        }
        let content = ui::vbox(12);
        let head = ui::hbox(12);
        let titles = ui::vbox(2);
        titles.set_hexpand(true);
        titles.append(&ui::styled("Matches", &["title-1"]));
        titles.append(&ui::styled(&format!("{} matches for {}", s.matches.len(), s.name), &["dim-label"]));
        head.append(&titles);

        let mut maps: Vec<String> = s.matches.iter().map(|m| map_name(&m.m.map)).collect();
        maps.sort();
        maps.dedup();
        maps.insert(0, "All maps".into());
        let model = gtk::StringList::new(&maps.iter().map(String::as_str).collect::<Vec<_>>());
        let filter = gtk::DropDown::builder().model(&model).valign(gtk::Align::Center).build();
        head.append(&filter);
        content.append(&head);

        let list = super::match_list(&app, &s.matches);
        content.append(&list);
        let names: Vec<String> = s.matches.iter().map(|m| map_name(&m.m.map)).collect();
        filter.connect_selected_notify(move |d| {
            let wanted = (d.selected() > 0).then(|| maps[d.selected() as usize].clone());
            for (i, name) in names.iter().enumerate() {
                if let Some(row) = list.row_at_index(i as i32) {
                    row.set_visible(wanted.as_ref().is_none_or(|w| w == name));
                }
            }
        });
        Ok(ui::page(&content, 1100).upcast())
    })
}

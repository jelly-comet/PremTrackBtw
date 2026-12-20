//! Layouts that let a page fit a narrow window: a row of number columns
//! that drops the least important ones to leave its title room, a side
//! column that goes under the main one, and a square that shrinks with the
//! width.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// A title, then number columns; see [`super::columns`].
    #[derive(Default)]
    pub struct Columns {
        pub title_min: Cell<i32>,
        pub spacing: Cell<i32>,
        /// Groups of columns, by index among the columns, in the order they go.
        pub drop: RefCell<Vec<Vec<usize>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Columns {
        const NAME: &'static str = "Cs2aColumns";
        type Type = super::Columns;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Columns {}

    impl LayoutManagerImpl for Columns {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, widget: &gtk::Widget, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some((title, columns)) = split(widget) else { return (0, 0, -1, -1) };
            let widths = widths(&columns);
            if orientation == gtk::Orientation::Horizontal {
                let (title_min, title_nat) = size(&title, gtk::Orientation::Horizontal, -1);
                let fewest = self.total(&widths, &self.shown(&widths, -1));
                let all = self.total(&widths, &vec![true; widths.len()]);
                return (self.title_min.get().max(title_min) + self.gap(fewest) + fewest, title_nat + self.gap(all) + all, -1, -1);
            }
            let width = if for_size < 0 { self.measure(widget, gtk::Orientation::Horizontal, -1).1 } else { for_size };
            let (title_width, shown) = self.place(&title, &widths, width);
            let (mut min, mut nat) = size(&title, gtk::Orientation::Vertical, title_width);
            for (column, _) in columns.iter().zip(&shown).filter(|(_, s)| **s) {
                let (m, n) = size(column, gtk::Orientation::Vertical, -1);
                (min, nat) = (min.max(m), nat.max(n));
            }
            (min, nat, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _: i32) {
            let Some((title, columns)) = split(widget) else { return };
            let widths = widths(&columns);
            let (title_width, shown) = self.place(&title, &widths, width);
            let rtl = widget.direction() == gtk::TextDirection::Rtl;
            let at = |x: i32, w: i32| if rtl { width - x - w } else { x };
            title.size_allocate(&gtk::Allocation::new(at(0, title_width), 0, title_width, height), -1);
            let mut x = title_width + self.spacing.get();
            for ((column, w), show) in columns.iter().zip(&widths).zip(&shown) {
                column.set_child_visible(*show);
                if *show {
                    column.size_allocate(&gtk::Allocation::new(at(x, *w), 0, *w, height), -1);
                    x += w + self.spacing.get();
                }
            }
        }
    }

    impl Columns {
        /// Which columns show when they have `room`, dropping groups in
        /// turn; a negative `room` drops them all.
        fn shown(&self, widths: &[i32], room: i32) -> Vec<bool> {
            let mut shown = vec![true; widths.len()];
            for group in self.drop.borrow().iter() {
                if room >= 0 && self.total(widths, &shown) <= room {
                    break;
                }
                for &i in group {
                    if let Some(s) = shown.get_mut(i) {
                        *s = false;
                    }
                }
            }
            shown
        }

        fn total(&self, widths: &[i32], shown: &[bool]) -> i32 {
            let (sum, n) = widths.iter().zip(shown).filter(|(_, s)| **s).fold((0, 0), |(sum, n), (w, _)| (sum + w, n + 1));
            sum + self.spacing.get() * (n - 1).max(0)
        }

        fn gap(&self, columns_width: i32) -> i32 {
            if columns_width > 0 { self.spacing.get() } else { 0 }
        }

        /// For `width`: the title's width, and which columns show.
        fn place(&self, title: &gtk::Widget, widths: &[i32], width: i32) -> (i32, Vec<bool>) {
            let reserved = self.title_min.get().max(size(title, gtk::Orientation::Horizontal, -1).0);
            let shown = self.shown(widths, (width - reserved - self.spacing.get()).max(0));
            let used = self.total(widths, &shown);
            (width - used - self.gap(used), shown)
        }
    }

    /// A main child with a side column; see [`super::beside`].
    #[derive(Default)]
    pub struct Beside {
        pub main_min: Cell<i32>,
        pub side_max: Cell<i32>,
        pub spacing: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Beside {
        const NAME: &'static str = "Cs2aBeside";
        type Type = super::Beside;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Beside {}

    impl LayoutManagerImpl for Beside {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, widget: &gtk::Widget, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some((main, side)) = pair(widget) else { return (0, 0, -1, -1) };
            let side_width = self.side_width(&side);
            let spacing = self.spacing.get();
            if orientation == gtk::Orientation::Horizontal {
                let (main_min, main_nat) = size(&main, gtk::Orientation::Horizontal, -1);
                let side_min = size(&side, gtk::Orientation::Horizontal, -1).0;
                return (main_min.max(side_min), main_nat.max(self.main_min.get()) + spacing + side_width, -1, -1);
            }
            let width = if for_size < 0 { self.measure(widget, gtk::Orientation::Horizontal, -1).1 } else { for_size };
            let vertical = gtk::Orientation::Vertical;
            if self.side_by_side(width, side_width) {
                let (main_min, main_nat) = size(&main, vertical, width - spacing - side_width);
                let (side_min, side_nat) = size(&side, vertical, side_width);
                (main_min.max(side_min), main_nat.max(side_nat), -1, -1)
            } else {
                let (main_min, main_nat) = size(&main, vertical, width);
                let (side_min, side_nat) = size(&side, vertical, width);
                (main_min + spacing + side_min, main_nat + spacing + side_nat, -1, -1)
            }
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _: i32) {
            let Some((main, side)) = pair(widget) else { return };
            let side_width = self.side_width(&side);
            let spacing = self.spacing.get();
            if self.side_by_side(width, side_width) {
                let main_width = width - spacing - side_width;
                let rtl = widget.direction() == gtk::TextDirection::Rtl;
                let (main_x, side_x) = if rtl { (side_width + spacing, 0) } else { (0, main_width + spacing) };
                main.size_allocate(&gtk::Allocation::new(main_x, 0, main_width, height), -1);
                side.size_allocate(&gtk::Allocation::new(side_x, 0, side_width, height), -1);
            } else {
                let main_height = size(&main, gtk::Orientation::Vertical, width).1;
                main.size_allocate(&gtk::Allocation::new(0, 0, width, main_height), -1);
                let top = main_height + spacing;
                side.size_allocate(&gtk::Allocation::new(0, top, width, (height - top).max(0)), -1);
            }
        }
    }

    impl Beside {
        /// The side column's natural width, up to `side_max` unless it
        /// can't be narrower.
        fn side_width(&self, side: &gtk::Widget) -> i32 {
            let (min, nat) = size(side, gtk::Orientation::Horizontal, -1);
            nat.min(self.side_max.get()).max(min)
        }

        fn side_by_side(&self, width: i32, side_width: i32) -> bool {
            width >= self.main_min.get() + self.spacing.get() + side_width
        }
    }

    /// One child kept square; see [`super::square`].
    #[derive(Default)]
    pub struct Square {
        pub min: Cell<i32>,
        pub max: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Square {
        const NAME: &'static str = "Cs2aSquare";
        type Type = super::Square;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Square {}

    impl LayoutManagerImpl for Square {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, _: &gtk::Widget, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (min, max) = (self.min.get(), self.max.get());
            if orientation == gtk::Orientation::Horizontal {
                return (min, max, -1, -1);
            }
            let side = if for_size < 0 { max } else { for_size.clamp(min, max) };
            (side, side, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _: i32) {
            if let Some(child) = widget.first_child() {
                size(&child, gtk::Orientation::Horizontal, -1);
                child.size_allocate(&gtk::Allocation::new(0, 0, width, height), -1);
            }
        }
    }

    fn size(widget: &gtk::Widget, orientation: gtk::Orientation, for_size: i32) -> (i32, i32) {
        let (min, nat, _, _) = widget.measure(orientation, for_size);
        (min, nat)
    }

    fn children(widget: &gtk::Widget) -> Vec<gtk::Widget> {
        std::iter::successors(widget.first_child(), |c| c.next_sibling()).filter(|c| c.should_layout()).collect()
    }

    fn widths(columns: &[gtk::Widget]) -> Vec<i32> {
        columns.iter().map(|c| size(c, gtk::Orientation::Horizontal, -1).1).collect()
    }

    /// The first child and the rest.
    fn split(widget: &gtk::Widget) -> Option<(gtk::Widget, Vec<gtk::Widget>)> {
        let mut kids = children(widget);
        if kids.is_empty() {
            return None;
        }
        let first = kids.remove(0);
        Some((first, kids))
    }

    fn pair(widget: &gtk::Widget) -> Option<(gtk::Widget, gtk::Widget)> {
        let mut kids = children(widget).into_iter();
        Some((kids.next()?, kids.next()?))
    }
}

glib::wrapper! {
    pub struct Columns(ObjectSubclass<imp::Columns>) @extends gtk::LayoutManager;
}

glib::wrapper! {
    pub struct Beside(ObjectSubclass<imp::Beside>) @extends gtk::LayoutManager;
}

glib::wrapper! {
    pub struct Square(ObjectSubclass<imp::Square>) @extends gtk::LayoutManager;
}

fn container(children: &[&gtk::Widget], layout: impl IsA<gtk::LayoutManager>) -> gtk::Box {
    let container = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    for c in children {
        container.append(*c);
    }
    container.set_layout_manager(Some(layout));
    container
}

/// `title` with `columns` after it. When they don't all fit next to a
/// title at least `title_min` wide, the groups in `drop` (indices into
/// `columns`) go, in that order. What shows depends only on the width, so
/// rows of the same width show the same columns.
pub fn columns(title: &gtk::Widget, columns: &[gtk::Widget], drop: &[&[usize]], title_min: i32, spacing: i32) -> gtk::Box {
    let layout: Columns = glib::Object::new();
    layout.imp().title_min.set(title_min);
    layout.imp().spacing.set(spacing);
    layout.imp().drop.replace(drop.iter().map(|g| g.to_vec()).collect());
    let children: Vec<&gtk::Widget> = std::iter::once(title).chain(columns).collect();
    container(&children, layout)
}

/// `main` with `side` next to it, at its natural width up to `side_max`;
/// under it when that would leave `main` less than `main_min`.
pub fn beside(main: &impl IsA<gtk::Widget>, side: &impl IsA<gtk::Widget>, main_min: i32, side_max: i32, spacing: i32) -> gtk::Box {
    let layout: Beside = glib::Object::new();
    layout.imp().main_min.set(main_min);
    layout.imp().side_max.set(side_max);
    layout.imp().spacing.set(spacing);
    container(&[main.upcast_ref(), side.upcast_ref()], layout)
}

/// `child` in a square as wide as there is room for, from `min` to `max`.
pub fn square(child: &impl IsA<gtk::Widget>, min: i32, max: i32) -> gtk::Box {
    let layout: Square = glib::Object::new();
    layout.imp().min.set(min);
    layout.imp().max.set(max);
    container(&[child.upcast_ref()], layout)
}

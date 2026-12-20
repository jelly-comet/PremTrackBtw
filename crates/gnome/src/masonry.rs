//! A layout of groups with different heights in equal-width columns, as
//! many as fit, each group going under the shortest column so far: no group
//! leaves a hole under it, whatever the window's width.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

const SPACING: i32 = 12;

mod imp {
    use std::cell::Cell;

    use super::*;
    use crate::layout::children;

    #[derive(Default)]
    pub struct Masonry {
        pub max_columns: Cell<usize>,
        pub min_width: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Masonry {
        const NAME: &'static str = "PremTrackMasonry";
        type Type = super::Masonry;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Masonry {}

    impl LayoutManagerImpl for Masonry {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, widget: &gtk::Widget, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let kids = children(widget);
            let min = self.column_min(&kids);
            if orientation == gtk::Orientation::Horizontal {
                // One column narrower than `min_width` still fits a narrow window.
                let n = self.max_columns.get() as i32;
                return (widest(&kids), n * min + SPACING * (n - 1), -1, -1);
            }
            let total = self.place(&kids, if for_size < 0 { min } else { for_size }, min).2;
            (total, total, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, _: i32, _: i32) {
            let kids = children(widget);
            let (column_width, spots, _) = self.place(&kids, width, self.column_min(&kids));
            // The first column on the side where text starts.
            let rtl = widget.direction() == gtk::TextDirection::Rtl;
            for (child, (column, top, height)) in kids.iter().zip(spots) {
                let from_start = column as i32 * (column_width + SPACING);
                let x = if rtl { width - from_start - column_width } else { from_start };
                child.size_allocate(&gtk::Allocation::new(x, top, column_width, height), -1);
            }
        }
    }

    /// The widest child's minimum: every column can hold every group.
    fn widest(kids: &[gtk::Widget]) -> i32 {
        kids.iter().map(|c| c.measure(gtk::Orientation::Horizontal, -1).0).max().unwrap_or(0)
    }

    impl Masonry {
        /// How narrow a column can be when there are several: `min_width`,
        /// or wider if a group needs it.
        fn column_min(&self, kids: &[gtk::Widget]) -> i32 {
            widest(kids).max(self.min_width.get())
        }

        /// For `width`, with columns at least `column_min` wide unless there
        /// is only one: the columns' width, each child's column, top and
        /// height, and the height of it all.
        fn place(&self, kids: &[gtk::Widget], width: i32, column_min: i32) -> (i32, Vec<(usize, i32, i32)>, i32) {
            let fit = (width + SPACING) / (column_min + SPACING);
            let n = (fit.max(1) as usize).min(self.max_columns.get());
            let column_width = ((width - SPACING * (n as i32 - 1)) / n as i32).max(1);
            let mut bottoms = vec![0; n];
            let spots = kids
                .iter()
                .map(|c| {
                    // The first of the shortest, so groups read left to right.
                    let (column, top) = bottoms.iter().copied().enumerate().min_by_key(|(_, b)| *b).expect("a column");
                    let height = c.measure(gtk::Orientation::Vertical, column_width).1;
                    bottoms[column] = top + height + SPACING;
                    (column, top, height)
                })
                .collect();
            let total = bottoms.into_iter().max().unwrap_or(0) - SPACING;
            (column_width, spots, total.max(0))
        }
    }
}

glib::wrapper! {
    pub struct Masonry(ObjectSubclass<imp::Masonry>) @extends gtk::LayoutManager;
}

/// `groups` in columns at least `min_width` wide, at most `max_columns` of
/// them; in one column as narrow as the groups can be, below that.
pub fn new(groups: &[gtk::Widget], max_columns: usize, min_width: i32) -> gtk::Widget {
    let layout: Masonry = glib::Object::new();
    layout.imp().max_columns.set(max_columns.max(1));
    layout.imp().min_width.set(min_width);
    crate::layout::container(&groups.iter().collect::<Vec<_>>(), layout).upcast()
}

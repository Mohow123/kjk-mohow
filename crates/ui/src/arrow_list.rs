//! A page that is one list on the feedback page's layout, whose rows have
//! arrows at their ends: the Assign Screens and Assign Controllers pages.
//! Left and Right, and the arrows, change a row's value (`Rows::turn`). A
//! click between the arrows and Enter activate the row (`Rows::activate`).

use fmt_odyssey::gui::Control;

use crate::input::Key;
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::strings;
use crate::vm::ViewModel;

const LIST: &str = "LB_OPTIONS";

/// What such a page shows and does.
pub trait Rows: Default + Send + Sync {
    /// The page's name, its title and the text beside its list.
    const NAME: &'static str;
    const TITLE: &'static str;
    const HELP: &'static str;

    fn rows(&self, vm: &ViewModel) -> Vec<Row>;

    /// The value of row `index` goes on to the next one, or to the one before
    /// (`back`).
    fn turn(&mut self, vm: &ViewModel, index: usize, back: bool, out: &mut Vec<Intent>);

    fn activate(&mut self, vm: &ViewModel, index: usize, out: &mut Vec<Intent>) {
        self.turn(vm, index, false, out);
    }
}

/// The page that shows `R`.
#[derive(Default)]
pub struct ArrowList<R> {
    page: R,
    focus: Option<String>,
    /// The row last pointed at.
    row: usize,
    /// The part of that row the pointer was last on (`paint::ROW_MINUS`).
    part: usize,
}

fn words(text: &str) -> ControlState {
    ControlState {
        text: Some(strings::bytes(text)),
        ..ControlState::default()
    }
}

impl<R: Rows> Screen for ArrowList<R> {
    fn accept(&self) -> Option<&str> {
        Some("BTN_BACK")
    }

    fn id(&self) -> ScreenId {
        ScreenId(R::NAME)
    }

    fn layout(&self) -> &str {
        "optfeedback"
    }

    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.focus = Some(tag.to_string());
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LBL_TITLE" => words(R::TITLE),
            "LB_DESC" => words(R::HELP),
            LIST => ControlState {
                list: Some(ListView {
                    rows: self.page.rows(vm),
                    ..ListView::default()
                }),
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_BACK" => out.push(Intent::Close),
            "BTN_DEFAULT" => out.push(Intent::Setting("reset".into(), R::NAME.into())),
            _ => {}
        }
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if list == LIST {
            match self.part {
                crate::paint::ROW_MINUS => self.page.turn(vm, index, true, out),
                crate::paint::ROW_PLUS => self.page.turn(vm, index, false, out),
                _ => self.page.activate(vm, index, out),
            }
        }
    }

    fn select_cell(&mut self, list: &str, _: usize, part: usize, _: &ViewModel) {
        if list == LIST {
            self.part = part;
        }
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if list == LIST {
            ListMode::Instant
        } else {
            ListMode::Select
        }
    }

    /// Left and Right belong to the list while it has the focus, also when
    /// the row stays as it is. They do not move the focus to a button.
    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let back = match key {
            Key::Left => true,
            Key::Right => false,
            _ => return false,
        };
        let listed = self.focus.as_deref() == Some(LIST);
        if listed {
            self.page.turn(vm, self.row, back, out);
        }
        listed
    }

    fn scrolls(&self) -> Option<&str> {
        Some("LB_DESC")
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == LIST {
            self.row = index;
        }
    }

    fn fit_read(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        _: crate::skin::Source,
    ) {
        crate::screens::options::fit_rows(gui, textures, LIST);
    }

    fn first_focus(&self) -> Option<&str> {
        Some(LIST)
    }
}

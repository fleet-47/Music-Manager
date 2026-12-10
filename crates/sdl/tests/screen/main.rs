//! The home screen's seam: a state in, a frame drawn into ratatui's `TestBackend`, or a key,
//! click, paste or new state in and the commands out.

mod activity;
mod bar;
mod big_total;
mod borders;
mod choosing;
mod destinations_card;
mod destinations_form;
mod eject;
mod footer_and_help;
mod forms_and_lists;
mod glyphs;
mod headline;
mod height;
mod layout;
mod library_card;
mod library_chooser;
mod marks;
mod mouse;
mod notices;
mod paste_box;
mod quitting;
mod rate;
mod review;
mod short_cards;
mod signals;
mod source_lines;
mod sources_card;
mod sources_form;
mod stacked;
mod stage_keys;
mod support;
mod sync_out_card;
mod tools;
mod wake;

/// What every test returns.
type Test = Result<(), Box<dyn std::error::Error>>;

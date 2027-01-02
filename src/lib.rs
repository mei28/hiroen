//! hiroen (広縁) shows the state of one git repository in the terminal and changes nothing.
//!
//! Data flows one way. A key becomes an [`app`] action, an action may ask a [`model::Query`],
//! a thread asks [`git::Repository`], and the [`model::Answer`] becomes rows on a page.

pub mod app;
pub mod config;
pub mod functions;
pub mod git;
pub mod highlight;
mod history;
pub mod keys;
pub mod model;
pub mod patch;
pub mod rows;
pub mod run;
pub mod search;
mod syntax;
pub mod terminal;
pub mod text;
pub mod theme;
pub mod ui;

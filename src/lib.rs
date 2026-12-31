// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! The reusable core: log parsing, history, time left, diagnosis and incidents.  No networking here.

mod crash;
#[cfg(windows)]
pub mod gdi;
pub mod history;
pub mod incidents;
pub mod run;
mod tally;
pub mod text;
#[cfg(windows)]
pub mod win;
/// Stand-in clock for the parser's own tests on other systems; Spine itself only runs on Windows.
#[cfg(not(windows))]
#[path = "win_stub.rs"]
pub mod win;

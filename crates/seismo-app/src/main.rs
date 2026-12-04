//! Seismo, a fast task manager for Windows.

// Release builds are GUI apps, so Windows does not open a console window next to them.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {}

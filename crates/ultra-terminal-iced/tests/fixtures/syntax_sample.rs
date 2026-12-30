// Line comment
/// Doc comment
use std::fmt::Display;

#[derive(Debug)]
pub struct Pane<'a> {
    pub title: &'a str,
}

const LIMIT: usize = 42;

impl Pane<'_> {
    pub fn describe(&self, command: AppCommand) -> &'static str {
        let ratio = 1.5 * LIMIT as f32;
        println!("{} {ratio}\n", self.title);
        match command {
            AppCommand::NewTab => "Create a new tab.",
            _ => r"raw",
        }
    }
}

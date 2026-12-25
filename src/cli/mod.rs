mod args;
mod report;
mod run;

pub use args::{
    CheckOptions, CliError, Command, FixOptions, HelpTopic, PackOptions, TransformOptions,
    help_text, parse_args,
};
pub use report::{format_plan_json, format_plan_text};
pub use run::run;

pub const EXIT_OK: u8 = 0;
pub const EXIT_ERROR: u8 = 1;
pub const EXIT_STRICT_WARNING: u8 = 2;
pub const EXIT_USAGE: u8 = 64;

pub const DEFAULT_COMPRESSION_LEVEL: u8 = 6;

//! What this program calls itself. NeoDisk is a modified version of
//! SquirrelDisk. Whatever is upstream's keeps upstream's name: copyright,
//! releases, the agent on servers, `SQUIRRELDISK_…` variables.
//! `docs/neodisk/tools/bundle.py` reads the name and version from here.

pub const NAME: &str = "NeoDisk";
pub const VERSION: &str = "R1.2";
pub const MAKER: &str = "ANA OS";
/// What it is based on: the version of the package.
pub const UPSTREAM: &str = concat!("SquirrelDisk ", env!("CARGO_PKG_VERSION"));
/// The attribution line of the About section, with the address of this source.
pub const ATTRIBUTION: &str = "NeoDisk is based on SquirrelDisk (https://github.com/adileo/squirreldisk), AGPL-3.0. Source: https://github.com/lannyyuan/NeoDisk";

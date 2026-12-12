//! Follows code as it moves between files, merges and splits across a stack
//! of changes, tolerating small edits on the way.

pub mod align;
pub mod history;
pub mod lineage;
pub mod trace;
pub mod unified;

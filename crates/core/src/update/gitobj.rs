//! git's object ids, computed by acm (P5): the SHA-1 of a blob
//! (`blob <len>\0` and the bytes) and of a tree built again from its
//! entries (mode `40000` for a folder, entries in git's order), to check
//! that what was fetched is what the source's file list says.
//!
//! This is the skeleton of the foundation (unit F); the lock-file skills'
//! unit adds the hashing.

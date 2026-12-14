//! A disclosure: one header that shows or hides its content below it.
//!
//! The part owns its open flag by default, so a screen can hold several
//! independent "details" lines without state of its own; an app that needs to
//! drive the flag passes it in and the part becomes controlled.

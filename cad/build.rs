//! The key of what a design keeps already worked out, the same the CAD's own
//! programs of this version write: a design opens at once in either.
#[path = "../solidcraft-cli/evaluation_source.rs"]
#[allow(dead_code)]
mod evaluation_source;

fn main() {
    evaluation_source::stamp();
}

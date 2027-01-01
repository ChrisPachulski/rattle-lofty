//! Fixed workloads over rattle_lofty.
//!
//! Each prints a line: `<name> <iterations> <total_nanos> <checksum>`. The checksum depends on every
//! result, so two compilers that built this correctly print the same ones. Making the input and mixing the
//! results into the checksum are not timed.

mod tags;
mod tools;

fn main() {
    tags::run();
}

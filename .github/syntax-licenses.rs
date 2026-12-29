//! Prints the licenses of the syntax definitions that two-face brings, for licenses.sh. It is an
//! example of hiroen, so it asks the same version of two-face that hiroen links.

fn main() {
    print!("{}", two_face::acknowledgement::listing().to_md());
}

fn main() {
    friendly_crash::builder!()
        .desktop(true)
        .restart(true)
        .run(|| panic!("Example desktop panic"));
}

//! Sizes and places on a sheet, and the cut into printed pages.

#[test]
fn the_axis_finds_the_place_of_each_row_and_the_row_of_each_place() {
    let a = documents_core::sheet_grid::Axis::new(20.0, 1000, [(2, 0.0), (5, 50.0), (999, 10.0)]);
    let mut p = 0.0;
    for i in 0..1000 {
        assert_eq!(a.pos(i), p, "{i}");
        if a.size(i) > 0.0 {
            assert_eq!(a.at(p + 1.0), i);
        }
        p += a.size(i);
    }
    assert_eq!(a.total(), p);
    assert_eq!((a.step(1, true), a.step(3, false), a.step(0, false), a.at(1e9)), (3, 1, 0, 999));
}

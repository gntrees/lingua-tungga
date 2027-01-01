use lt_interp::host::dec_div;
use lt_interp::NumError;

#[test]
fn decimal_division_is_exact_at_nonzero_base_scale() {
    assert_eq!(dec_div((10, 1), (20, 1)), Ok((5, 1)));
    assert_eq!(dec_div((1, 2), (4, 2)), Ok((25, 2)));
    assert_eq!(dec_div((1000, 3), (8000, 3)), Ok((125, 3)));
    assert_eq!(dec_div((10, 1), (-20, 1)), Ok((-5, 1)));
    assert_eq!(dec_div((0, 2), (20, 1)), Ok((0, 2)));
    assert_eq!(dec_div((1, 1), (3, 1)), Err(NumError::NonTerminating));
    assert_eq!(dec_div((1, 0), (0, 0)), Err(NumError::DivisionByZero));
}

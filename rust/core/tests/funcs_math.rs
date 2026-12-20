//! Math, trigonometry and engineering functions. Expected values are from Microsoft's documentation and LibreOffice Calc (where
//! LibreOffice differs from Excel, Excel's value is used and a comment says so).
use documents_core::{parse_ref, Sheet, Value};

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::new();
    for (a, v) in cells {
        let (r, c) = parse_ref(a).unwrap();
        s.set(r, c, v);
    }
    s
}

fn shown(s: &Sheet, a: &str) -> String {
    let (r, c) = parse_ref(a).unwrap();
    s.display(r, c)
}

fn one(f: &str) -> String {
    shown(&sheet(&[("Z1", f)]), "Z1")
}

/// The number a formula gives.
fn val(f: &str) -> f64 {
    let s = sheet(&[("Z1", f)]);
    match s.value(0, 25) {
        Value::Number(n) => n,
        v => panic!("{f} gave {v:?}"),
    }
}

/// Checks a formula's number to a relative tolerance of 1e-12 (and an absolute one of 1e-14 near zero).
fn near(f: &str, want: f64) {
    near_tol(f, want, 1e-12);
}

fn near_tol(f: &str, want: f64, tol: f64) {
    let got = val(f);
    assert!((got - want).abs() <= tol * want.abs().max(1e-2), "{f}: got {got:e}, want {want:e}");
}

fn all(cases: &[(&str, &str)]) {
    for (f, want) in cases {
        assert_eq!(one(f), *want, "{f}");
    }
}

#[test]
fn inverse_trigonometry() {
    near("=ACOS(0.5)", std::f64::consts::FRAC_PI_3);
    near("=ACOS(-1)", std::f64::consts::PI);
    near("=ACOSH(10)", 2.99322284612638);
    near("=ACOT(2)", 0.463647609000806);
    near("=ACOT(0)", std::f64::consts::FRAC_PI_2);
    near("=ACOT(-2)", 2.67794504458899);
    near("=ACOTH(6)", 0.168236118310606);
    near("=ACOTH(-3)", -0.346573590279973);
    near("=ASIN(-0.5)", -std::f64::consts::FRAC_PI_6);
    near("=ASINH(-2.5)", -1.64723114637110);
    near("=ATAN(-100)", -1.56079666010823);
    near("=ATAN2(1,1)", std::f64::consts::FRAC_PI_4);
    near("=ATAN2(-1,-1)", -2.35619449019234);
    near("=ATAN2(-1,0)", std::f64::consts::PI);
    near("=ATANH(-0.1)", -0.100335347731076);
    all(&[
        ("=ACOS(1.5)", "#NUM!"),
        ("=ACOSH(0.5)", "#NUM!"),
        ("=ACOTH(0.5)", "#NUM!"),
        ("=ASIN(2)", "#NUM!"),
        ("=ATANH(1)", "#NUM!"),
        ("=ATAN2(0,0)", "#DIV/0!"),
        ("=ATAN2(0,1)", "1.570796327"),
        ("=ACOS(\"x\")", "#VALUE!"),
        ("=ACOS()", "#ERR!"),
    ]);
}

#[test]
fn trigonometry() {
    near("=COS(1.047)", 0.500171074597070);
    near("=COS(RADIANS(60))", 0.5);
    near("=COSH(4)", 27.3082328360165);
    near("=COT(30)", -0.156119952161659);
    near("=COTH(2)", 1.03731472072755);
    near("=CSC(15)", 1.53778056154085);
    near("=CSCH(1.5)", 0.469642440595172);
    near("=SEC(45)", 1.90359440740442);
    near("=SECH(0.5)", 0.886818883970074);
    near("=SIN(PI()/2)", 1.0);
    near("=SINH(-0.5)", -0.521095305493747);
    near("=TAN(0.785)", 0.999203990105043);
    near("=TANH(-2)", -0.964027580075817);
    near("=DEGREES(PI())", 180.0);
    near("=RADIANS(270)", 4.71238898038469);
    near("=SQRTPI(2)", 2.506628274631);
    assert!(val("=SIN(PI())").abs() < 1e-15);
    all(&[
        ("=COT(0)", "#DIV/0!"),
        ("=CSC(0)", "#DIV/0!"),
        ("=COTH(0)", "#DIV/0!"),
        ("=CSCH(0)", "#DIV/0!"),
        ("=SQRTPI(-1)", "#NUM!"),
        ("=SIN(2^27)", "#NUM!"),
        ("=SECH(1000)", "0"),
        ("=COSH(1000)", "#NUM!"),
    ]);
}

#[test]
fn rounding_to_parity_and_multiples() {
    all(&[
        ("=EVEN(1.5)", "2"),
        ("=EVEN(3)", "4"),
        ("=EVEN(2)", "2"),
        ("=EVEN(-1)", "-2"),
        ("=EVEN(0)", "0"),
        ("=ODD(1.5)", "3"),
        ("=ODD(3)", "3"),
        ("=ODD(2)", "3"),
        ("=ODD(-1)", "-1"),
        ("=ODD(-2)", "-3"),
        ("=ODD(0)", "1"),
        ("=MROUND(10,3)", "9"),
        ("=MROUND(-10,-3)", "-9"),
        ("=MROUND(1.3,0.2)", "1.4"),
        ("=MROUND(7.5,5)", "10"),
        ("=MROUND(5,0)", "0"),
        // LibreOffice gives 6; Excel's help says that numbers of different signs are #NUM!.
        ("=MROUND(5,-2)", "#NUM!"),
        ("=QUOTIENT(5,2)", "2"),
        ("=QUOTIENT(4.5,3.1)", "1"),
        ("=QUOTIENT(-10,3)", "-3"),
        ("=QUOTIENT(1,0)", "#DIV/0!"),
        ("=CEILING.MATH(24.3,5)", "25"),
        ("=CEILING.MATH(6.7)", "7"),
        ("=CEILING.MATH(-8.1,2)", "-8"),
        ("=CEILING.MATH(-5.5,2,-1)", "-6"),
        ("=CEILING.MATH(-5.5,2,1)", "-6"),
        ("=CEILING.MATH(5,0)", "0"),
        ("=_xlfn.CEILING.MATH(-5.5,2,-1)", "-6"),
        ("=CEILING.PRECISE(4.3)", "5"),
        ("=CEILING.PRECISE(-4.3)", "-4"),
        ("=CEILING.PRECISE(4.3,2)", "6"),
        ("=CEILING.PRECISE(4.3,-2)", "6"),
        ("=CEILING.PRECISE(-4.3,2)", "-4"),
        ("=CEILING.PRECISE(-4.3,-2)", "-4"),
        ("=ISO.CEILING(4.3)", "5"),
        ("=ISO.CEILING(-4.3)", "-4"),
        ("=ISO.CEILING(4.3,2)", "6"),
        ("=ISO.CEILING(-4.3,-2)", "-4"),
        ("=FLOOR.MATH(24.3,5)", "20"),
        ("=FLOOR.MATH(6.7)", "6"),
        ("=FLOOR.MATH(-8.1,2)", "-10"),
        ("=FLOOR.MATH(-5.5,2,-1)", "-4"),
        ("=FLOOR.MATH(-5.5,2,1)", "-4"),
        ("=FLOOR.PRECISE(-3.2,-1)", "-4"),
        ("=FLOOR.PRECISE(3.2)", "3"),
        ("=FLOOR.PRECISE(-3.2,1)", "-4"),
        ("=FLOOR.PRECISE(3.2,-1)", "3"),
        ("=FLOOR.PRECISE(3.2,0)", "0"),
    ]);
}

#[test]
fn factorials_and_combinations() {
    all(&[
        ("=FACT(5)", "120"),
        ("=FACT(1.9)", "1"),
        ("=FACT(0)", "1"),
        ("=FACT(-1)", "#NUM!"),
        ("=FACT(171)", "#NUM!"),
        ("=FACTDOUBLE(6)", "48"),
        ("=FACTDOUBLE(7)", "105"),
        ("=FACTDOUBLE(0)", "1"),
        ("=FACTDOUBLE(-1)", "#NUM!"),
        ("=COMBIN(8,2)", "28"),
        ("=COMBIN(10,0)", "1"),
        ("=COMBIN(8.9,2.9)", "28"),
        ("=COMBIN(5,6)", "#NUM!"),
        ("=COMBIN(-1,2)", "#NUM!"),
        ("=COMBINA(4,3)", "20"),
        ("=COMBINA(10,3)", "220"),
        ("=COMBINA(0,2)", "#NUM!"),
        ("=PERMUT(100,3)", "970200"),
        ("=PERMUT(3,2)", "6"),
        ("=PERMUT(5,0)", "1"),
        ("=PERMUT(3,4)", "#NUM!"),
        ("=PERMUTATIONA(3,2)", "9"),
        ("=PERMUTATIONA(2,2)", "4"),
        ("=PERMUTATIONA(2.9,3.9)", "8"),
        ("=PERMUTATIONA(0,0)", "1"),
        ("=PERMUTATIONA(-1,2)", "#NUM!"),
        ("=_xlfn.PERMUTATIONA(10,3)", "1000"),
        ("=MULTINOMIAL(2,3,4)", "1260"),
        ("=MULTINOMIAL(1,2)", "3"),
        ("=MULTINOMIAL(-1,2)", "#NUM!"),
    ]);
    near("=FACT(170)", 7.25741561530799e306);
    near("=COMBIN(100,50)", 1.00891344545564e29);
}

#[test]
fn gcd_and_lcm() {
    let s = sheet(&[("A1", "24"), ("A2", "36"), ("A3", ""), ("B1", "=GCD(A1:A3)"), ("B2", "=LCM(A1:A3,10)")]);
    assert_eq!(shown(&s, "B1"), "12");
    assert_eq!(shown(&s, "B2"), "360");
    all(&[
        ("=GCD(5,2)", "1"),
        ("=GCD(24,36)", "12"),
        ("=GCD(7,1)", "1"),
        ("=GCD(5,0)", "5"),
        ("=GCD(3.9,6)", "3"),
        ("=GCD(-1,2)", "#NUM!"),
        ("=GCD(\"a\",2)", "#VALUE!"),
        ("=LCM(5,2)", "10"),
        ("=LCM(24,36)", "72"),
        ("=LCM(0,5)", "0"),
        ("=LCM(-1,2)", "#NUM!"),
        ("=LCM(2^30,3^19)", "#NUM!"),
    ]);
}

#[test]
fn sums_of_squares_and_series() {
    all(&[
        ("=SUMSQ(3,4)", "25"),
        ("=SUMSQ(1,2,3)", "14"),
        ("=SUMX2MY2({2,3,9,1,8,7,5},{6,5,11,7,5,4,4})", "-55"),
        ("=SUMX2PY2({2,3,9,1,8,7,5},{6,5,11,7,5,4,4})", "521"),
        ("=SUMXMY2({2,3,9,1,8,7,5},{6,5,11,7,5,4,4})", "79"),
        // LibreOffice gives #VALUE!; Excel gives #N/A for arrays of different sizes.
        ("=SUMXMY2({1,2},{1,2,3})", "#N/A"),
        ("=SERIESSUM(2,1,1,{1,2,3})", "34"),
        ("=SERIESSUM(2,1,1,{1,\"a\",3})", "#VALUE!"),
    ]);
    // Pairs where one value is not a number are skipped.
    let s = sheet(&[
        ("A1", "1"),
        ("A2", "x"),
        ("A3", "3"),
        ("B1", "2"),
        ("B2", "5"),
        ("B3", ""),
        ("C1", "=SUMX2PY2(A1:A3,B1:B3)"),
        ("C2", "=SUMSQ(A1:A3)"),
    ]);
    assert_eq!(shown(&s, "C1"), "5");
    assert_eq!(shown(&s, "C2"), "10");
    near_tol("=SERIESSUM(PI()/4,0,2,{1,-0.5,0.041666667,-0.001388889})", 0.707103214923601, 1e-12);
}

#[test]
fn random_numbers() {
    for _ in 0..200 {
        let r = val("=RAND()");
        assert!((0.0..1.0).contains(&r));
        let b = val("=RANDBETWEEN(-3,4)");
        assert!(b == b.trunc() && (-3.0..=4.0).contains(&b));
    }
    assert_ne!(val("=RAND()"), val("=RAND()"));
    // Each cell of a spilled RANDBETWEEN is drawn on its own.
    let s = sheet(&[("A1", "=RANDBETWEEN({1;1;1},1000000)")]);
    assert!(shown(&s, "A1") != shown(&s, "A2") || shown(&s, "A2") != shown(&s, "A3"));
    all(&[("=RANDBETWEEN(1,1)", "1"), ("=RANDBETWEEN(5,1)", "#NUM!"), ("=RAND(1)", "#ERR!")]);
}

#[test]
fn roman_arabic_and_bases() {
    all(&[
        ("=ROMAN(499,0)", "CDXCIX"),
        ("=ROMAN(499,1)", "LDVLIV"),
        ("=ROMAN(499,2)", "XDIX"),
        ("=ROMAN(499,3)", "VDIV"),
        ("=ROMAN(499,4)", "ID"),
        ("=ROMAN(2013)", "MMXIII"),
        ("=ROMAN(1999,1)", "MLMVLIV"),
        ("=ROMAN(1999,2)", "MXMIX"),
        ("=ROMAN(1999,3)", "MVMIV"),
        ("=ROMAN(1999,4)", "MIM"),
        ("=ROMAN(45,1)", "VL"),
        ("=ROMAN(3999)", "MMMCMXCIX"),
        ("=ROMAN(0)", ""),
        ("=ROMAN(4000)", "#VALUE!"),
        ("=ROMAN(-1)", "#VALUE!"),
        ("=ARABIC(\"LVII\")", "57"),
        ("=ARABIC(\"mcmxii\")", "1912"),
        ("=ARABIC(\"\")", "0"),
        ("=ARABIC(\"-XL\")", "-40"),
        ("=ARABIC(\"ABC\")", "#VALUE!"),
        ("=BASE(7,2)", "111"),
        ("=BASE(100,16)", "64"),
        ("=BASE(15,2,10)", "0000001111"),
        ("=BASE(255,36)", "73"),
        ("=BASE(-1,2)", "#NUM!"),
        ("=BASE(10,1)", "#NUM!"),
        ("=DECIMAL(\"FF\",16)", "255"),
        ("=DECIMAL(\"ff\",16)", "255"),
        ("=DECIMAL(\"111\",2)", "7"),
        ("=DECIMAL(\"zap\",36)", "45745"),
        ("=DECIMAL(\"12\",2)", "#NUM!"),
    ]);
}

#[test]
fn round_and_friends() {
    near("=ROUND(2.966,12)", 2.966);
    near("=ROUNDUP(2.966,12)", 2.966);
    near("=ROUND(1234567.891,20)", 1234567.891);
    all(&[
        // Excel gives -3 and -1.48 (halves away from zero); tests/engine.rs keeps the Kotlin engine's halves toward +infinity.
        ("=ROUND(-2.5,0)", "-3"),
        ("=ROUND(2.5,0)", "3"),
        ("=ROUND(1.005,2)", "1.01"),
        ("=ROUND(2.15,1)", "2.2"),
        ("=ROUND(-1.475,2)", "-1.48"),
        ("=ROUND(1.475,2)", "1.48"),
        ("=ROUND(21.5,-1)", "20"),
        ("=ROUND(626.3,-3)", "1000"),
        ("=ROUND(1.98,-1)", "0"),
        ("=ROUND(-50.55,-2)", "-100"),
        ("=ROUND(5,-400)", "0"),
        ("=ROUNDUP(3.2,0)", "4"),
        ("=ROUNDUP(-3.14159,1)", "-3.2"),
        ("=ROUNDUP(31415.92654,-2)", "31500"),
        ("=ROUNDDOWN(-3.14159,1)", "-3.1"),
        ("=ROUNDDOWN(31415.92654,-2)", "31400"),
        ("=ROUNDDOWN(0.3/0.1,0)", "3"),
        ("=TRUNC(-8.9)", "-8"),
        ("=TRUNC(8.96,1)", "8.9"),
        ("=INT(-8.9)", "-9"),
        ("=INT(0.9999999999)", "0"),
        ("=CEILING(2.5,1)", "3"),
        ("=CEILING(-2.5,-2)", "-4"),
        ("=CEILING(-2.5,2)", "-2"),
        ("=CEILING(1.5,0.1)", "1.5"),
        ("=CEILING(2.5,-1)", "#NUM!"),
        ("=CEILING(5,0)", "0"),
        ("=FLOOR(3.7,2)", "2"),
        ("=FLOOR(-2.5,-2)", "-2"),
        ("=FLOOR(-2.5,2)", "-4"),
        ("=FLOOR(2.5,-2)", "#NUM!"),
        ("=FLOOR(1.58,0.1)", "1.5"),
        ("=FLOOR(5,0)", "#DIV/0!"),
    ]);
}

#[test]
fn sum_and_product_count_typed_logicals() {
    let s = sheet(&[
        ("A1", "TRUE"),
        ("A2", "2"),
        ("A3", "'5"),
        ("B1", "=SUM(A1:A3)"),
        ("B2", "=SUM(A1)"),
        ("B3", "=PRODUCT(A1:A3,3)"),
        ("B4", "=SUM(A1:A3,TRUE)"),
        ("B5", "=PRODUCT(A3)"),
    ]);
    assert_eq!(shown(&s, "B1"), "2");
    assert_eq!(shown(&s, "B2"), "0");
    assert_eq!(shown(&s, "B3"), "6");
    assert_eq!(shown(&s, "B4"), "3");
    assert_eq!(shown(&s, "B5"), "0");
    all(&[
        ("=SUM(TRUE,TRUE)", "2"),
        // Text typed as an argument counts when it is a number (LibreOffice gives #VALUE!).
        ("=SUM(TRUE,\"2\",3)", "6"),
        ("=SUM(\"a\",1)", "#VALUE!"),
        ("=SUM(1,1/0)", "#DIV/0!"),
        ("=PRODUCT(TRUE,5)", "5"),
        ("=PRODUCT(2,\"3\")", "6"),
        ("=PRODUCT(FALSE,5)", "0"),
        ("=SUM({1,2,3})", "6"),
        ("=SUM({TRUE,2})", "2"),
    ]);
}

#[test]
fn elementwise_spill() {
    let s = sheet(&[
        ("A1", "1.5"),
        ("A2", "-1"),
        ("A3", "4"),
        ("B1", "=EVEN(A1:A3)"),
        ("C1", "=DEC2BIN(A1:A3*2)"),
        ("D1", "=FACT(A1:A3)"),
        ("E1", "=ROUND(A1:A3/3,2)"),
    ]);
    assert_eq!((shown(&s, "B1"), shown(&s, "B2"), shown(&s, "B3")), ("2".into(), "-2".into(), "4".into()));
    assert_eq!((shown(&s, "C1"), shown(&s, "C2"), shown(&s, "C3")), ("11".into(), "1111111110".into(), "1000".into()));
    assert_eq!((shown(&s, "D1"), shown(&s, "D2"), shown(&s, "D3")), ("1".into(), "#NUM!".into(), "24".into()));
    assert_eq!((shown(&s, "E1"), shown(&s, "E2"), shown(&s, "E3")), ("0.5".into(), "-0.33".into(), "1.33".into()));
}

#[test]
fn base_conversions() {
    all(&[
        ("=BIN2DEC(1100100)", "100"),
        ("=BIN2DEC(1111111111)", "-1"),
        ("=BIN2DEC(12)", "#NUM!"),
        ("=BIN2DEC(11111111111)", "#NUM!"),
        ("=BIN2HEX(11111011,4)", "00FB"),
        ("=BIN2HEX(1110)", "E"),
        ("=BIN2HEX(1111111111)", "FFFFFFFFFF"),
        ("=BIN2OCT(1001,3)", "011"),
        ("=BIN2OCT(1100100)", "144"),
        ("=BIN2OCT(1111111111)", "7777777777"),
        ("=DEC2BIN(9,4)", "1001"),
        ("=DEC2BIN(-100)", "1110011100"),
        ("=DEC2BIN(511)", "111111111"),
        ("=DEC2BIN(-512)", "1000000000"),
        ("=DEC2BIN(512)", "#NUM!"),
        ("=DEC2BIN(9,2)", "#NUM!"),
        ("=DEC2BIN(TRUE)", "#VALUE!"),
        ("=DEC2HEX(100,4)", "0064"),
        ("=DEC2HEX(-54)", "FFFFFFFFCA"),
        ("=DEC2HEX(28)", "1C"),
        ("=DEC2HEX(64,1)", "#NUM!"),
        ("=DEC2HEX(549755813887)", "7FFFFFFFFF"),
        ("=DEC2HEX(549755813888)", "#NUM!"),
        ("=DEC2OCT(58,3)", "072"),
        ("=DEC2OCT(-100)", "7777777634"),
        ("=DEC2OCT(9.9)", "11"),
        ("=HEX2BIN(\"F\",8)", "00001111"),
        ("=HEX2BIN(\"B7\")", "10110111"),
        ("=HEX2BIN(\"FFFFFFFFFF\")", "1111111111"),
        ("=HEX2BIN(\"1FF\")", "111111111"),
        ("=HEX2BIN(\"200\")", "#NUM!"),
        ("=HEX2DEC(\"A5\")", "165"),
        ("=HEX2DEC(\"FFFFFFFF5B\")", "-165"),
        ("=HEX2DEC(\"3DA408B9\")", "1034160313"),
        ("=HEX2DEC(\"G\")", "#NUM!"),
        ("=HEX2OCT(\"F\",3)", "017"),
        ("=HEX2OCT(\"3B4E\")", "35516"),
        ("=HEX2OCT(\"FFFFFFFF00\")", "7777777400"),
        ("=OCT2BIN(3,3)", "011"),
        ("=OCT2BIN(7777777000)", "1000000000"),
        ("=OCT2DEC(54)", "44"),
        ("=OCT2DEC(7777777533)", "-165"),
        ("=OCT2DEC(8)", "#NUM!"),
        ("=OCT2HEX(100,4)", "0040"),
        ("=OCT2HEX(7777777533)", "FFFFFFFF5B"),
    ]);
}

#[test]
fn bits_delta_and_gestep() {
    all(&[
        ("=BITAND(1,5)", "1"),
        ("=BITAND(13,25)", "9"),
        ("=BITAND(-1,5)", "#NUM!"),
        // LibreOffice cuts 1.5 to 1; Excel's help asks for whole numbers.
        ("=BITAND(1.5,5)", "#NUM!"),
        ("=BITAND(2^48-1,1)", "1"),
        ("=BITAND(2^48,1)", "#NUM!"),
        ("=BITOR(23,10)", "31"),
        ("=BITXOR(5,3)", "6"),
        ("=BITLSHIFT(4,2)", "16"),
        ("=BITLSHIFT(4,-1)", "2"),
        ("=BITRSHIFT(13,2)", "3"),
        ("=BITRSHIFT(13,-2)", "52"),
        ("=BITLSHIFT(1,47)", "140737488355328"),
        // Excel: a result of 2^48 or more is #NUM! (LibreOffice allows it).
        ("=BITLSHIFT(1,48)", "#NUM!"),
        ("=DELTA(5,4)", "0"),
        ("=DELTA(5,5)", "1"),
        ("=DELTA(0.5,0)", "0"),
        ("=DELTA(0)", "1"),
        ("=DELTA(\"a\",1)", "#VALUE!"),
        ("=GESTEP(5,4)", "1"),
        ("=GESTEP(5,5)", "1"),
        ("=GESTEP(-4,-5)", "1"),
        ("=GESTEP(-1)", "0"),
    ]);
}

#[test]
fn error_function() {
    near("=ERF(0.745)", 0.707928920095738);
    near("=ERF(1)", 0.842700792949715);
    near("=ERF(0,1.5)", 0.966105146475311);
    near("=ERF(1,2)", 0.152621472069238);
    near("=ERF(-1)", -0.842700792949715);
    near("=ERF(3)", 0.999977909503001);
    near("=ERF(0.1)", 0.112462916018285);
    near("=ERF.PRECISE(0.745)", 0.707928920095738);
    near("=ERFC(1)", 0.157299207050285);
    near("=ERFC(0.5)", 0.479500122186954);
    near("=ERFC(-1)", 1.84270079294972);
    near("=ERFC(2.5)", 0.000406952017444959);
    near("=ERFC(5)", 1.53745979442804e-12);
    near("=ERFC(10)", 2.08848758376255e-45);
    near("=ERFC.PRECISE(1)", 0.157299207050285);
    all(&[("=ERF(6)", "1"), ("=ERFC(30)", "0"), ("=ERFC(-30)", "2"), ("=ERF(TRUE)", "#VALUE!")]);
}

#[test]
fn convert_units() {
    near("=CONVERT(1,\"lbm\",\"kg\")", 0.45359237);
    near("=CONVERT(68,\"F\",\"C\")", 20.0);
    near("=CONVERT(CONVERT(100,\"ft\",\"m\"),\"ft\",\"m\")", 9.290304);
    near("=CONVERT(1,\"mi\",\"km\")", 1.609344);
    near("=CONVERT(1,\"in\",\"cm\")", 2.54);
    near("=CONVERT(1,\"gal\",\"l\")", 3.785411784);
    near("=CONVERT(1,\"kbyte\",\"bit\")", 8000.0);
    near("=CONVERT(1,\"kibyte\",\"byte\")", 1024.0);
    near("=CONVERT(1,\"Gibyte\",\"Mbyte\")", 1073.741824);
    near("=CONVERT(1,\"Mibit\",\"bit\")", 1048576.0);
    near("=CONVERT(100,\"C\",\"K\")", 373.15);
    near("=CONVERT(0,\"K\",\"F\")", -459.67);
    near("=CONVERT(1,\"Rank\",\"K\")", 5.0 / 9.0);
    near("=CONVERT(100,\"Reau\",\"C\")", 125.0);
    near("=CONVERT(1,\"hr\",\"sec\")", 3600.0);
    near("=CONVERT(1,\"yr\",\"day\")", 365.25);
    near("=CONVERT(1,\"mn\",\"sec\")", 60.0);
    near("=CONVERT(1,\"m^2\",\"ft^2\")", 10.7639104167097);
    near("=CONVERT(1,\"km2\",\"m2\")", 1e6);
    near("=CONVERT(1,\"ha\",\"m2\")", 10000.0);
    near("=CONVERT(1,\"m3\",\"l\")", 1000.0);
    near("=CONVERT(1,\"cup\",\"ml\")", 236.5882365);
    near("=CONVERT(1,\"mph\",\"m/s\")", 0.44704);
    near("=CONVERT(1,\"kn\",\"km/h\")", 1.852);
    near("=CONVERT(1,\"mm\",\"in\")", 0.0393700787401575);
    near("=CONVERT(1,\"dam\",\"m\")", 10.0);
    near("=CONVERT(1,\"T\",\"ga\")", 10000.0);
    near("=CONVERT(1,\"eV\",\"J\")", 1.602176487e-19);
    near("=CONVERT(1,\"atm\",\"Pa\")", 101325.0);
    near("=CONVERT(1,\"Wh\",\"J\")", 3600.0);
    near("=CONVERT(1,\"dyn\",\"N\")", 1e-5);
    // Excel's current constants (LibreOffice still has older ones for these units).
    near("=CONVERT(1,\"BTU\",\"J\")", 1055.05585262);
    near("=CONVERT(1,\"HP\",\"W\")", 745.69987158227);
    near("=CONVERT(1,\"cal\",\"J\")", 4.1868);
    near("=CONVERT(1,\"lbf\",\"N\")", 4.4482216152605);
    near("=CONVERT(1,\"ly\",\"m\")", 9460730472580800.0);
    near("=CONVERT(1,\"psi\",\"Pa\")", 6894.75729316836);
    near("=CONVERT(1,\"ton\",\"kg\")", 907.18474);
    near("=CONVERT(1,\"stone\",\"kg\")", 6.35029318);
    near("=CONVERT(1,\"flb\",\"J\")", 1.3558179483314);
    near("=CONVERT(1,\"PS\",\"W\")", 735.49875);
    near("=CONVERT(1,\"GRT\",\"m3\")", 2.8316846592);
    near("=CONVERT(1,\"Picapt\",\"in\")", 1.0 / 72.0);
    all(&[
        ("=CONVERT(2.5,\"ft\",\"sec\")", "#N/A"),
        ("=CONVERT(1,\"xyz\",\"m\")", "#N/A"),
        ("=CONVERT(1,\"KM\",\"m\")", "#N/A"),
        ("=CONVERT(1,\"kft\",\"m\")", "#N/A"),
        ("=CONVERT(1,\"kHz\",\"Hz\")", "#N/A"),
        ("=CONVERT(\"a\",\"m\",\"ft\")", "#VALUE!"),
    ]);
}

#[test]
fn complex_numbers() {
    all(&[
        ("=COMPLEX(3,4)", "3+4i"),
        ("=COMPLEX(3,4,\"j\")", "3+4j"),
        ("=COMPLEX(0,1)", "i"),
        ("=COMPLEX(1,0)", "1"),
        ("=COMPLEX(0,-1)", "-i"),
        ("=COMPLEX(1.5,-2.25)", "1.5-2.25i"),
        ("=COMPLEX(0,0)", "0"),
        ("=COMPLEX(1,1,\"k\")", "#VALUE!"),
        ("=IMABS(\"5+12i\")", "13"),
        ("=IMAGINARY(\"3+4i\")", "4"),
        ("=IMAGINARY(\"0-j\")", "-1"),
        ("=IMAGINARY(4)", "0"),
        ("=IMAGINARY(\"2.5e-3j\")", "0.0025"),
        ("=IMREAL(\"6-9i\")", "6"),
        ("=IMREAL(\"1e2+3i\")", "100"),
        ("=IMREAL(\"+3-4i\")", "3"),
        ("=IMARGUMENT(\"-1\")", "3.141592654"),
        ("=IMARGUMENT(\"0\")", "#DIV/0!"),
        ("=IMCONJUGATE(\"3+4i\")", "3-4i"),
        ("=IMCONJUGATE(\"-i\")", "i"),
        ("=IMSUM(\"3+4i\",\"5-3i\")", "8+i"),
        ("=IMSUM({\"1\",\"2i\"},\"3\")", "4+2i"),
        // Excel does not mix i and j (LibreOffice does).
        ("=IMSUM(\"1+i\",\"1+j\")", "#VALUE!"),
        ("=IMSUB(\"13+4i\",\"5+3i\")", "8+i"),
        ("=IMPRODUCT(\"3+4i\",\"5-3i\")", "27+11i"),
        ("=IMPRODUCT(\"1+2i\",30)", "30+60i"),
        ("=IMDIV(\"-238+240i\",\"10+24i\")", "5+12i"),
        ("=IMDIV(\"1\",\"0\")", "#NUM!"),
        ("=IMPOWER(\"2+3i\",3)", "-46+9.00000000000001i"),
        ("=IMPOWER(\"i\",2)", "-1+1.22464679914735E-16i"),
        ("=IMPOWER(\"4\",0.5)", "2"),
        ("=IMSQRT(\"1+i\")", "1.09868411346781+0.455089860562227i"),
        ("=IMEXP(\"1+i\")", "1.46869393991589+2.28735528717884i"),
        ("=IMLN(\"3+4i\")", "1.6094379124341+0.927295218001612i"),
        ("=IMLN(\"0\")", "#NUM!"),
        ("=IMLOG10(\"3+4i\")", "0.698970004336019+0.402719196273373i"),
        ("=IMLOG2(\"3+4i\")", "2.32192809488736+1.33780421245098i"),
        ("=IMSIN(\"4+3i\")", "-7.61923172032141-6.548120040911i"),
        ("=IMCOS(\"1+i\")", "0.833730025131149-0.988897705762865i"),
        ("=IMTAN(\"1+i\")", "0.271752585319512+1.08392332733869i"),
        ("=IMSINH(\"1+i\")", "0.634963914784736+1.29845758141598i"),
        ("=IMCOSH(\"1+i\")", "0.833730025131149+0.988897705762865i"),
        ("=IMSEC(\"1+i\")", "0.498337030555187+0.591083841721045i"),
        ("=IMCOT(\"1+i\")", "0.217621561854403-0.868014142895925i"),
        ("=IMABS(\"abc\")", "#NUM!"),
        ("=IMABS(TRUE)", "#VALUE!"),
    ]);
}

#[test]
fn bessel_functions() {
    // Microsoft's examples.
    near_tol("=BESSELI(1.5,1)", 0.981666428, 1e-9);
    near_tol("=BESSELJ(1.9,2)", 0.329925728, 1e-9);
    near_tol("=BESSELK(1.5,1)", 0.277387804, 1e-8);
    near_tol("=BESSELY(2.5,1)", 0.145918138, 1e-9);
    near("=BESSELI(1.5,0)", 1.64672318977289);
    near("=BESSELI(10,3)", 1758.38071661085);
    near("=BESSELI(-2,1)", -1.59063685463733);
    near("=BESSELI(0.01,5)", 2.60417751738049e-14);
    near("=BESSELI(50,2)", 2.81643064024519e20);
    near("=BESSELJ(5,0)", -0.177596771314338);
    near("=BESSELJ(5,1)", -0.327579137591465);
    near("=BESSELJ(-3,1)", -0.339058958525936);
    near("=BESSELJ(10,10)", 0.207486106633359);
    near("=BESSELJ(0.5,8)", 3.75822315479761e-10);
    near("=BESSELJ(100,3)", 0.0762842017203317);
    near("=BESSELJ(30,50)", 2.05816566315642e-8);
    // K by Excel's (and LibreOffice's) polynomial approximations.
    near("=BESSELK(1.5,0)", 0.21380556576365);
    near("=BESSELK(0.1,0)", 2.42706902927493);
    near("=BESSELK(5,3)", 0.00829176837140317);
    near("=BESSELK(20,1)", 5.88305734212124e-10);
    near("=BESSELK(0.01,4)", 4799960000.26439);
    near("=BESSELY(2.5,0)", 0.498070359615232);
    near("=BESSELY(0.1,0)", -1.53423865135037);
    near("=BESSELY(0.1,1)", -6.45895109470203);
    near_tol("=BESSELY(10,2)", -0.00586808244220866, 1e-11);
    near_tol("=BESSELY(30,5)", 0.0316273592892641, 1e-11);
    near("=BESSELY(1,6)", -2570.78024322915);
    near("=BESSELY(100,0)", -0.0772443133650831);
    all(&[
        ("=BESSELJ(0,0)", "1"),
        ("=BESSELJ(0,2)", "0"),
        ("=BESSELI(2,-1)", "#NUM!"),
        ("=BESSELK(0,1)", "#NUM!"),
        ("=BESSELY(-1,0)", "#NUM!"),
        ("=BESSELJ(\"a\",1)", "#VALUE!"),
        ("=BESSELI(800,1)", "#NUM!"),
    ]);
}

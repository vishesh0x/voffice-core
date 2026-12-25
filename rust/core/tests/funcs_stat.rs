//! The statistical functions (stat.rs, stat_prob.rs, stat_reg.rs). Expected values are from LibreOffice Calc where it agrees with
//! Excel, else from Excel's documentation (noted).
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

/// The value of a cell as a number (panics on anything else).
fn number(s: &Sheet, a: &str) -> f64 {
    let (r, c) = parse_ref(a).unwrap();
    match s.value(r, c) {
        Value::Number(n) => n,
        v => panic!("{a}: expected a number, got {v:?}"),
    }
}

/// Whether `got` is `want` to 10 significant digits (LibreOffice writes 15).
fn near(got: f64, want: f64) -> bool {
    got == want || (got - want).abs() <= 1e-10 * want.abs().max(1e-300) || (want.abs() < 1e-300 && got.abs() < 1e-300)
}

thread_local! {
    static FAILS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn fail(m: String) {
    FAILS.with(|f| f.borrow_mut().push(m));
}

/// Fails the test with every mismatch found by `c` and `e`.
fn done() {
    let all = FAILS.with(|f| std::mem::take(&mut *f.borrow_mut()));
    assert!(all.is_empty(), "{} mismatches:\n{}", all.len(), all.join("\n"));
}

/// Formula `f` gives the number `want`.
fn c(f: &str, want: f64) {
    let s = sheet(&[("Z1", f)]);
    let (r, col) = parse_ref("Z1").unwrap();
    match s.value(r, col) {
        Value::Number(n) if near(n, want) => {}
        Value::Number(n) => fail(format!("{f}: got {n:e}, want {want:e}")),
        v => fail(format!("{f}: got {v:?}, want {want}")),
    }
}

/// Formula `f` is shown as `want` (an error code or text).
fn e(f: &str, want: &str) {
    let got = one(f);
    if got != want {
        fail(format!("{f}: got {got}, want {want}"));
    }
}

#[allow(dead_code)]
fn t(f: &str, want: &str) {
    e(f, want)
}

#[test]
fn distributions() {
    c("=NORM.DIST(1.3,0.5,2,TRUE)", 0.655421741610324);
    c("=NORM.DIST(1.3,0.5,2,FALSE)", 0.184135070151662);
    c("=NORM.DIST(-40,0,1,TRUE)", 0.0);
    c("=NORMDIST(42,40,1.5,TRUE)", 0.908788780274132);
    e("=NORM.DIST(1,0,0,TRUE)", "#NUM!");
    c("=NORM.INV(0.908789,40,1.5)", 42.0000020095662);
    c("=NORM.INV(0.001,0,1)", -3.09023230616781);
    c("=NORM.INV(1e-300,0,1)", -37.0470962993612);
    c("=NORMINV(0.5,3,2)", 3.0);
    e("=NORM.INV(1,0,1)", "#NUM!"); // LibreOffice: #VALUE!
    c("=NORM.S.DIST(1.333333,TRUE)", 0.908788725604095);
    c("=NORM.S.DIST(1.333333,FALSE)", 0.164010147569367);
    c("=NORM.S.DIST(-8.5,TRUE)", 9.47953482220325E-018);
    c("=NORM.S.DIST(8.5,TRUE)", 1.0);
    c("=NORMSDIST(-1.5)", 0.066807201268858);
    c("=NORM.S.INV(0.908789)", 1.33333467304411);
    c("=NORM.S.INV(0.02)", -2.05374891063182);
    c("=NORM.S.INV(0.999999)", 4.75342430881709);
    c("=NORMSINV(1e-10)", -6.36134090240406);
    e("=NORM.S.INV(0)", "#NUM!"); // LibreOffice: #VALUE!
    c("=LOGNORM.DIST(4,3.5,1.2,TRUE)", 0.0390835557068005);
    c("=LOGNORM.DIST(4,3.5,1.2,FALSE)", 0.0176175966818192);
    c("=LOGNORMDIST(4,3.5,1.2)", 0.0390835557068005);
    e("=LOGNORM.DIST(0,3.5,1.2,TRUE)", "#NUM!"); // Excel: x <= 0 is #NUM! (LibreOffice: 0)
    c("=LOGNORM.INV(0.039084,3.5,1.2)", 4.00002521868064);
    c("=LOGINV(0.7,1,0.5)", 3.53318685816402);
    c("=T.DIST(60,1,TRUE)", 0.994695326367377);
    c("=T.DIST(8,3,FALSE)", 0.000736906520946927);
    c("=T.DIST(-1.5,4.7,TRUE)", 0.104);
    c("=T.DIST(0.3,1000,TRUE)", 0.617880247916421);
    c("=T.DIST(-40,3,TRUE)", 0.0000171903403945793);
    e("=T.DIST(1,0.5,TRUE)", "#NUM!");
    c("=T.DIST.2T(1.959999998,60)", 0.0546449299759211);
    c("=T.DIST.2T(0.5,2)", 0.666666666666667);
    e("=T.DIST.2T(-1,2)", "#NUM!");
    c("=T.DIST.RT(1.959999998,60)", 0.0273224649879605);
    c("=T.DIST.RT(-2,5)", 0.949030260585071);
    c("=TDIST(1.959999998,60,2)", 0.0546449299759211);
    c("=TDIST(1.959999998,60,1)", 0.0273224649879605);
    e("=TDIST(1,2,3)", "#NUM!");
    c("=T.INV(0.75,2)", 0.816496580927726);
    c("=T.INV(0.1,10)", -1.37218364111034);
    c("=T.INV(0.999,3)", 10.2145318524073);
    c("=T.INV(1e-8,1)", -31830988.618379056); // -1/tan(πp); LibreOffice loses digits here
    c("=T.INV(0.5,7)", 0.0);
    c("=T.INV.2T(0.546449,60)", 0.606533075825754);
    c("=T.INV.2T(0.05,1)", 12.7062047361747);
    c("=T.INV.2T(1e-12,4)", 1565.08351516786);
    c("=T.INV.2T(1,4)", 0.0);
    c("=TINV(0.05,30)", 2.04227245630124);
    c("=T.INV(0.3,2.9)", -0.617213399848367);
    c("=CHISQ.DIST(0.5,1,TRUE)", 0.520499877813047);
    c("=CHISQ.DIST(2,3,FALSE)", 0.207553748710297);
    c("=CHISQ.DIST(0,2,FALSE)", 0.5); // the density of e^(-x/2)/2 at 0 (LibreOffice: 0)
    c("=CHISQ.DIST(100,3,TRUE)", 1.0);
    c("=CHISQ.DIST.RT(18.307,10)", 0.0500005890913981);
    c("=CHISQ.DIST.RT(200,10)", 1.61393053369773E-037);
    c("=CHIDIST(18.307,10)", 0.0500005890913981);
    e("=CHISQ.DIST(-1,2,TRUE)", "#NUM!");
    e("=CHISQ.DIST(1,0.5,TRUE)", "#NUM!");
    c("=CHISQ.INV(0.93,1)", 3.28302028675954);
    c("=CHISQ.INV(0.6,2)", 1.83258146374831);
    c("=CHISQ.INV(1e-10,5)", 0.00032335571462497);
    c("=CHISQ.INV(0.999999,300)", 431.141357722541);
    c("=CHISQ.INV.RT(0.050001,10)", 18.3069734569611);
    c("=CHIINV(0.5,1)", 0.454936423119572);
    c("=CHISQ.INV.RT(1e-15,3)", 72.9425178414428);
    e("=CHISQ.INV(1,3)", "#NUM!");
    c("=F.DIST(15.2069,6,4,TRUE)", 0.990000043002763);
    c("=F.DIST(15.2069,6,4,FALSE)", 0.00122379170878317);
    c("=F.DIST(0.5,1,1,FALSE)", 0.300105438719035);
    c("=F.DIST.RT(15.2068649,6,4)", 0.0099999999524646);
    c("=FDIST(15.2068649,6,4)", 0.0099999999524646);
    c("=F.DIST(2,3.9,5,TRUE)", 0.767376081999922);
    c("=F.INV(0.01,6,4)", 0.109309914124579);
    c("=F.INV(0.5,1,1)", 1.0);
    c("=F.INV.RT(0.01,6,4)", 15.2068648611575);
    c("=FINV(0.01,6,4)", 15.2068648611575);
    c("=F.INV.RT(1e-9,2,30)", 44.7160755830246);
    c("=F.INV(0.99999,100,3)", 2685.70082307436);
    c("=BINOM.DIST(6,10,0.5,FALSE)", 0.205078125);
    c("=BINOM.DIST(6,10,0.5,TRUE)", 0.828125);
    c("=BINOMDIST(6.9,10.2,0.3,TRUE)", 0.9894079216);
    c("=BINOM.DIST(0,10,0,FALSE)", 1.0);
    c("=BINOM.DIST(10,10,1,TRUE)", 1.0);
    c("=BINOM.DIST(400,1000,0.42,TRUE)", 0.105574515290734);
    e("=BINOM.DIST(11,10,0.5,TRUE)", "#NUM!");
    c("=BINOM.DIST.RANGE(60,0.75,48)", 0.0839749674290475); // exact sums (Excel docs: 0.084, 0.524)
    c("=BINOM.DIST.RANGE(60,0.75,45,50)", 0.5236297934718872);
    e("=BINOM.DIST.RANGE(60,0.75,50,45)", "#NUM!");
    c("=BINOM.INV(6,0.5,0.75)", 4.0);
    c("=BINOM.INV(1000,0.3,0.01)", 267.0);
    c("=CRITBINOM(10,0.2,0.999)", 6.0);
    c("=BINOM.INV(10,0.2,0)", 0.0);
    c("=BINOM.INV(10,0.2,1)", 10.0);
    c("=NEGBINOM.DIST(10,5,0.25,TRUE)", 0.313514058478177);
    c("=NEGBINOM.DIST(10,5,0.25,FALSE)", 0.0550486603751779);
    c("=NEGBINOMDIST(10,5,0.25)", 0.0550486603751779);
    c("=NEGBINOM.DIST(0,1,0.5,TRUE)", 0.5);
    c("=HYPGEOM.DIST(1,4,8,20,TRUE)", 0.465428276573787);
    c("=HYPGEOM.DIST(1,4,8,20,FALSE)", 0.363261093911249);
    c("=HYPGEOMDIST(1,4,8,20)", 0.363261093911249);
    c("=HYPGEOM.DIST(30,100,400,1000,TRUE)", 0.0193234013361931);
    c("=HYPGEOM.DIST(50,100,400,1000,TRUE)", 0.987533136689473);
    e("=HYPGEOM.DIST(5,4,8,20,TRUE)", "#NUM!");
    c("=POISSON.DIST(2,5,TRUE)", 0.124652019483081);
    c("=POISSON.DIST(2,5,FALSE)", 0.0842243374885683);
    c("=POISSON(2.7,5,TRUE)", 0.124652019483081);
    c("=POISSON.DIST(0,0,TRUE)", 1.0); // Excel: only a mean < 0 is #NUM! (LibreOffice: also 0)
    c("=POISSON.DIST(100,80,TRUE)", 0.986831145124067);
    e("=POISSON.DIST(-1,5,TRUE)", "#NUM!");
    c("=EXPON.DIST(0.2,10,TRUE)", 0.864664716763387);
    c("=EXPON.DIST(0.2,10,FALSE)", 1.35335283236613);
    c("=EXPONDIST(1e-10,1,TRUE)", 9.999999999500001e-11); // 1 - e^-x without cancellation
    e("=EXPON.DIST(1,0,TRUE)", "#NUM!");
    c("=GAMMA(2.5)", 1.32934038817914);
    c("=GAMMA(-3.75)", 0.267866128861416);
    e("=GAMMA(0)", "#NUM!");
    e("=GAMMA(-2)", "#NUM!");
    c("=GAMMA(0.0001)", 9999.42288323162);
    c("=GAMMA(170.5)", 5.56209241456E+305);
    e("=GAMMA(172)", "#NUM!");
    c("=GAMMA(10)", 362880.0);
    c("=GAMMA.DIST(10.00001131,9,2,FALSE)", 0.032639130418294);
    c("=GAMMA.DIST(10.00001131,9,2,TRUE)", 0.0680940038697872);
    c("=GAMMADIST(0.5,0.3,1,TRUE)", 0.813811804674393);
    c("=GAMMA.DIST(0,1,1,FALSE)", 1.0);
    e("=GAMMA.DIST(1,0,1,TRUE)", "#NUM!");
    c("=GAMMA.INV(0.068094,9,2)", 10.0000111914372);
    c("=GAMMAINV(0.5,0.1,3)", 0.00178017331338067);
    c("=GAMMA.INV(0.999,200,0.5)", 123.282939684987);
    c("=GAMMA.INV(0,2,2)", 0.0);
    c("=GAMMALN(4)", 1.79175946922806);
    c("=GAMMALN(0.5)", 0.5723649429247);
    c("=GAMMALN(1000.5)", 5908.67417584868);
    c("=GAMMALN.PRECISE(4.5)", 2.45373657084244);
    e("=GAMMALN(0)", "#NUM!");
    c("=BETA.DIST(2,8,10,TRUE,1,3)", 0.685470581054688);
    c("=BETA.DIST(2,8,10,FALSE,1,3)", 1.4837646484375);
    c("=BETA.DIST(0.3,0.5,0.5,TRUE)", 0.369010119565545);
    c("=BETA.DIST(0.3,0.5,0.5,FALSE)", 0.694609118042857);
    c("=BETADIST(2,8,10,1,3)", 0.685470581054688);
    e("=BETA.DIST(4,8,10,TRUE,1,3)", "#NUM!");
    c("=BETA.DIST(0.999,300,2,TRUE)", 0.962919141802929);
    c("=BETA.INV(0.685470581,8,10,1,3)", 1.99999999996314);
    c("=BETAINV(0.2,4,5)", 0.303225844664082);
    c("=BETA.INV(0.5,0.3,0.7)", 0.158774686978501);
    e("=BETA.INV(0,2,3)", "#NUM!"); // Excel: probability <= 0 is #NUM! (LibreOffice: 0)
    c("=BETA.INV(1,2,3)", 1.0);
    c("=WEIBULL.DIST(105,20,100,TRUE)", 0.929581390069277);
    c("=WEIBULL.DIST(105,20,100,FALSE)", 0.0355888640245043);
    c("=WEIBULL(1,1,1,FALSE)", 0.367879441171442);
    e("=WEIBULL.DIST(-1,1,1,TRUE)", "#NUM!");
    c("=CONFIDENCE(0.05,2.5,50)", 0.692951912174839);
    c("=CONFIDENCE.NORM(0.05,2.5,50)", 0.692951912174839);
    c("=CONFIDENCE.T(0.05,1,50)", 0.28419685549573);
    e("=CONFIDENCE.T(0.05,1,1)", "#DIV/0!");
    e("=CONFIDENCE(1,1,1)", "#NUM!");
    c("=PHI(0.75)", 0.301137432154804);
    c("=PHI(-3)", 0.00443184841193801);
    c("=GAUSS(2)", 0.477249868051821);
    c("=GAUSS(-0.0001)", -0.0000398942279736529);
    c("=GAUSS(1e-10)", 0.0000000000398942280401433);
    c("=FISHER(0.75)", 0.972955074527657);
    e("=FISHER(1)", "#NUM!");
    c("=FISHERINV(0.972955)", 0.749999967394148);
    c("=STANDARDIZE(42,40,1.5)", 1.33333333333333);
    e("=STANDARDIZE(42,40,0)", "#NUM!"); // Excel: sd <= 0 is #NUM!
    c("=T.TEST({3,4,5,8,9,1,2,4,5},{6,19,3,2,14,4,5,17,1},2,1)", 0.196015784925282);
    c("=T.TEST({3,4,5,8,9,1,2,4,5},{6,19,3,2,14,4,5,17,1},1,2)", 0.0959979433801984);
    c("=T.TEST({3,4,5,8,9,1,2,4,5},{6,19,3,2,14,4,5,17,1},2,3)", 0.202293923368678);
    c("=TTEST({3,4,5,8,9,1,2,4,5},{6,19,3,2,14,4,5,17},2,3)", 0.1358423123748);
    e("=T.TEST({3,4,5,8,9,1,2,4,5},{6,19,3,2,14,4,5,17},2,1)", "#N/A"); // Excel: paired with different counts
    e("=T.TEST({1,2},{3,4},3,1)", "#NUM!");
    c("=CHISQ.TEST({58,35;11,25;10,23},{45.35,47.65;17.56,18.44;16.09,16.91})", 0.00030819201700831);
    c("=CHITEST({1,2,3,4},{2,2,2,4})", 0.801251956901201);
    e("=CHISQ.TEST({1,2},{1,2,3})", "#N/A"); // Excel: different sizes are #N/A
    c("=F.TEST({6,7,9,15,21},{20,28,31,38,40})", 0.648317846786175);
    c("=FTEST({6,7,9,15,21,30},{20,28,31,38,40})", 0.787148331967031);
    e("=F.TEST({1},{2,3})", "#DIV/0!"); // Excel: fewer than 2 values is #DIV/0!
    c("=Z.TEST({3,6,7,8,6,5,4,2,1,9},4)", 0.0905741968513638);
    c("=Z.TEST({3,6,7,8,6,5,4,2,1,9},6)", 0.86304338912953);
    c("=ZTEST({3,6,7,8,6,5,4,2,1,9},6,2)", 0.922635538257311);
    c("=PROB({0,1,2,3},{0.2,0.3,0.1,0.4},2)", 0.1);
    c("=PROB({0,1,2,3},{0.2,0.3,0.1,0.4},1,3)", 0.8);
    e("=PROB({0,1,2,3},{0.2,0.3,0.1,0.5},1,3)", "#NUM!"); // Excel: probabilities not adding up to 1
    done();
}

#[test]
fn distributions_hard() {
    c("=NORM.S.INV(1e-300)", -37.0470962993612);
    c("=NORM.S.INV(0.5000001)", 0.000000250662827331165);
    c("=NORM.S.INV(0.975)", 1.95996398454005);
    c("=NORM.S.DIST(-37,TRUE)", 5.72557122252407E-300);
    c("=NORM.S.DIST(0.0001,TRUE)", 0.500039894227974);
    c("=T.DIST(2.5,1000000,TRUE)", 0.993790255248275);
    c("=T.DIST.RT(30,2)", 0.00055463134097983);
    c("=T.DIST.RT(1000,5)", 9.49006556598985E-015);
    c("=T.DIST(0.1,1,FALSE)", 0.315158303152268);
    c("=T.DIST(5,100,FALSE)", 0.00000508005823472728);
    c("=T.INV.2T(0.5,1000000)", 0.674489995576722);
    c("=T.INV(0.9999999,2)", 2236.067642678063); // (2p-1)/sqrt(2p(1-p)); LibreOffice loses digits here
    c("=T.INV.2T(1e-20,10)", 274.842385316223);
    c("=CHISQ.INV(0.5,100000)", 99999.3333341279);
    c("=CHISQ.INV(0.01,0.5e2)", 29.7066826988413);
    c("=CHISQ.INV.RT(0.3,1)", 1.07419417085758);
    c("=CHISQ.DIST(1e-5,1,TRUE)", 0.0025231283168056);
    c("=CHISQ.DIST(5000,4000,TRUE)", 1.0);
    c("=CHISQ.DIST.RT(5000,4000)", 1.66331560387878E-025);
    c("=GAMMA.INV(0.3,0.01,1)", 2.91741719174598E-053);
    c("=GAMMA.INV(0.99,0.05,10)", 10.8762740009181);
    c("=GAMMA.INV(1e-12,3,1)", 0.000181720314626374);
    c("=GAMMA.INV(0.5,1000,1)", 999.666686426949);
    c("=GAMMA.DIST(0.001,0.01,1,TRUE)", 0.938570652526129);
    c("=GAMMA.DIST(50,30,1,TRUE)", 0.999083171138544);
    c("=GAMMA.DIST(3,1e5,1,TRUE)", 0.0);
    c("=GAMMA.DIST(100500,1e5,1,TRUE)", 0.942896730009387);
    c("=BETA.INV(0.3,0.05,0.07)", 0.00000150691245372571);
    c("=BETA.INV(0.999,1000,2000)", 0.360227645220242);
    c("=BETA.INV(0.001,1000,2000)", 0.307071926672911);
    c("=BETA.INV(0.7,1,1)", 0.7);
    c("=BETA.INV(0.2,50,0.5)", 0.983629523773246);
    c("=BETA.DIST(0.5,1000,1000,TRUE)", 0.500000000000009);
    c("=BETA.DIST(0.47,1000,1000,TRUE)", 0.00362252473144422);
    c("=BETA.DIST(0.47,1000,1000,FALSE)", 0.972043987043116);
    c("=BETA.DIST(0.01,0.1,10,TRUE)", 0.824489670906702);
    c("=BETA.DIST(0.5,1,1,FALSE)", 1.0);
    c("=BETA.DIST(0.2,0.5,3,FALSE)", 1.34164078649987);
    c("=F.INV(0.001,1,1)", 0.00000246740515896793);
    c("=F.INV(0.9,200,300)", 1.17785486511891);
    c("=F.INV.RT(0.5,1,100)", 0.458262714634323);
    c("=F.DIST(0.01,1,1,TRUE)", 0.063451034861107);
    c("=F.DIST(3,200,300,FALSE)", 8.06130238171469E-017);
    c("=F.DIST.RT(100,2,2)", 0.0099009900990099);
    c("=BINOM.DIST(300000,1000000,0.3,TRUE)", 0.500493319078237);
    c("=BINOM.DIST(300000,1000000,0.3,FALSE)", 0.000870563154623559);
    c("=BINOM.DIST(1,1000000,1e-7,FALSE)", 0.0904837503942692);
    c("=BINOM.DIST(3,50,0.001,TRUE)", 0.999999778018112);
    c("=BINOM.INV(1000000,0.3,0.5)", 300000.0);
    c("=BINOM.INV(50,0.001,0.9999)", 2.0);
    c("=POISSON.DIST(100000,100000,TRUE)", 0.500841043143349);
    c("=POISSON.DIST(99000,100000,FALSE)", 0.00000840127193455477);
    c("=POISSON.DIST(3,0.001,TRUE)", 0.999999999999958);
    c("=POISSON.DIST(0,1e-9,FALSE)", 0.999999999);
    c("=HYPGEOM.DIST(300,1000,3000,10000,TRUE)", 0.516050290017955);
    c("=HYPGEOM.DIST(300,1000,3000,10000,FALSE)", 0.0290095841421338);
    c("=HYPGEOM.DIST(250,1000,3000,10000,TRUE)", 0.000129926792997657);
    c("=HYPGEOM.DIST(350,1000,3000,10000,TRUE)", 0.999858113686095);
    c("=HYPGEOM.DIST(0,5,10,50,TRUE)", 0.310562782004569);
    c("=HYPGEOM.DIST(5,5,10,50,TRUE)", 1.0);
    c("=HYPGEOM.DIST(4,5,10,50,TRUE)", 0.99988106250826);
    c("=NEGBINOM.DIST(1000,500,0.3,TRUE)", 0.00284411055150979);
    c("=NEGBINOM.DIST(1000,500,0.3,FALSE)", 0.000148873974159135);
    c("=NEGBINOM.DIST(0,3,1,FALSE)", 1.0);
    e("=WEIBULL.DIST(0,0.5,1,FALSE)", "#NUM!");
    c("=WEIBULL.DIST(0,1,2,FALSE)", 0.5);
    c("=WEIBULL.DIST(1e-8,2,1,TRUE)", 1e-16); // 1 - e^-x without cancellation
    c("=LOGNORM.DIST(1e-5,0,1,FALSE)", 6.58561599261676E-025);
    c("=GAMMALN(1e-10)", 23.0258509298827);
    c("=GAMMALN(0.9999)", 0.000057729791561249);
    c("=GAMMALN(2.0001)", 0.0000422816581126612);
    c("=GAMMALN(1e10)", 220258509288.811);
    c("=GAMMA(0.5)", 1.77245385090552);
    c("=GAMMA(-0.5)", -3.54490770181103);
    c("=GAMMA(30.3)", 2.44428502915426E+031);
    c("=GAMMA(1e-200)", 1E+200);
    c("=CONFIDENCE.T(0.01,3,5)", 6.17704146431804);
    c("=CONFIDENCE.NORM(0.0001,1,1000000)", 0.00389059188641312);
    c("=FISHER(-0.999999)", -7.25432861924767);
    c("=FISHERINV(-30)", -1.0);
    c("=FISHER(0)", 0.0);
    c("=NORM.INV(0.3,-5,0.001)", -5.00052440051271);
    c("=LOGNORM.INV(1e-10,0,1)", 0.00172704935389838);
    done();
}

/// The inverse distributions give back the probability, to 12 digits, across shapes and tails.
#[test]
fn inverse_round_trips() {
    let ps = ["1e-12", "0.001", "0.2", "0.5", "0.77", "0.999", "0.9999999"];
    let shapes = ["0.05", "0.5", "1", "2.5", "30", "1000"];
    // A1 is the inverse, A2 the distribution at A1. Where A1 is near 1 its own rounding limits A2 (the distance to 1 keeps only
    // part of its digits), so the tolerance grows there.
    let check = |inv: String, dist: &str, want: f64| {
        let s = sheet(&[("A1", &inv), ("A2", dist)]);
        let (x, got) = (number(&s, "A1"), number(&s, "A2"));
        if x == 1.0 {
            return; // a beta root within rounding of 1
        }
        let tol = if x > 0.99 && x < 1.0 { 1e-15 / (1.0 - x) } else { 1e-12 };
        assert!((got - want).abs() <= tol * want, "{inv} = {x}: {got} vs {want}");
    };
    for p in ps {
        let pv: f64 = p.parse().unwrap();
        check(format!("=NORM.S.INV({p})"), "=NORM.S.DIST(A1,TRUE)", pv);
        for a in shapes {
            check(format!("=GAMMA.INV({p},{a},2)"), &format!("=GAMMA.DIST(A1,{a},2,TRUE)"), pv);
            for b in shapes {
                // The smaller tail is the precise one: compare there.
                let inv = format!("=BETA.INV({p},{a},{b})");
                if pv <= 0.5 {
                    check(inv, &format!("=BETA.DIST(A1,{a},{b},TRUE)"), pv);
                } else {
                    check(inv, &format!("=1-BETA.DIST(A1,{a},{b},TRUE)"), 1.0 - pv);
                }
            }
        }
        for n in ["1", "2", "7", "100", "100000"] {
            check(format!("=CHISQ.INV.RT({p},{n})"), &format!("=CHISQ.DIST.RT(A1,{n})"), pv);
            check(format!("=T.INV.2T({p},{n})"), &format!("=T.DIST.2T(A1,{n})"), pv);
            for m in ["1", "3", "50"] {
                check(format!("=F.INV.RT({p},{m},{n})"), &format!("=F.DIST.RT(A1,{m},{n})"), pv);
            }
        }
    }
}
#[test]
fn descriptive() {
    c("=AVERAGEA({1,2,3},TRUE)", 1.75);
    c("=AVERAGEA(1,2,\"3\")", 2.0); // Excel counts text typed as an argument (LibreOffice: 1)
    c("=MAXA({-1,-2},-3)", -1.0);
    c("=MINA({1,2},5)", 1.0);
    c("=MAXA(-5,-3)", -3.0);
    c("=STDEVA(1,2,3,4,TRUE)", 1.30384048104053);
    c("=STDEVPA(1,2,3,4,TRUE)", 1.16619037896906);
    c("=VARA(10,20,30)", 100.0);
    c("=VARPA(10,20,30)", 66.6666666666667);
    e("=VARA(5)", "#DIV/0!");
    c("=LARGE({3,5,3,5,4,4,2,4,6,7},3)", 5.0);
    c("=LARGE({3,5,3,5,4,4,2,4,6,7},7)", 4.0);
    e("=LARGE({3,5,3},0)", "#NUM!"); // LibreOffice: #VALUE!
    e("=LARGE({3,5,3},4)", "#NUM!");
    c("=SMALL({3,4,5,2,3,4,6,4,7},4)", 4.0);
    c("=SMALL({1,4,8,3,7,12,54,8,23},2)", 3.0);
    c("=SMALL({1,2,3},2.1)", 3.0); // Excel rounds k up, as for LARGE (LibreOffice rounds down for SMALL)
    c("=RANK(3.5,{7,3.5,3.5,1,2},1)", 3.0);
    c("=RANK(7,{7,3.5,3.5,1,2})", 1.0);
    c("=RANK.EQ(3.5,{7,3.5,3.5,1,2})", 2.0);
    c("=RANK.AVG(3.5,{7,3.5,3.5,1,2})", 2.5);
    c("=RANK.AVG(94,{89,88,92,101,94,97,95})", 4.0);
    c("=RANK.AVG(3.5,{7,3.5,3.5,1,2},1)", 3.5);
    e("=RANK(9,{7,3.5,3.5,1,2})", "#N/A");
    c("=PERCENTILE({1,3,2,4},0.3)", 1.9);
    c("=PERCENTILE.INC({1,3,2,4},0.3)", 1.9);
    c("=PERCENTILE.INC({1,3,2,4},1)", 4.0);
    e("=PERCENTILE.INC({1,3,2,4},1.1)", "#NUM!");
    c("=PERCENTILE.EXC({1,2,3,6,6,6,7,8,9},0.25)", 2.5);
    e("=PERCENTILE.EXC({1,2,3,6,6,6,7,8,9},0)", "#NUM!");
    e("=PERCENTILE.EXC({1,2,3,6,6,6,7,8,9},0.01)", "#NUM!");
    c("=PERCENTILE.EXC({1,2,3,6,6,6,7,8,9},0.9)", 9.0);
    c("=QUARTILE({1,2,4,7,8,9,10,12},1)", 3.5);
    c("=QUARTILE.INC({1,2,4,7,8,9,10,12},3)", 9.25);
    c("=QUARTILE.INC({1,2,4,7,8,9,10,12},4.9)", 12.0);
    e("=QUARTILE.INC({1,2,4,7,8,9,10,12},5)", "#NUM!");
    c("=QUARTILE.EXC({6,7,15,36,39,40,41,42,43,47,49},1)", 15.0);
    c("=QUARTILE.EXC({6,7,15,36,39,40,41,42,43,47,49},3)", 43.0);
    e("=QUARTILE.EXC({6,7,15,36,39,40,41,42,43,47,49},0)", "#NUM!");
    c("=PERCENTRANK({13,12,11,8,4,3,2,1,1,1},2)", 0.333);
    c("=PERCENTRANK.INC({13,12,11,8,4,3,2,1,1,1},4)", 0.555); // Excel cuts digits (docs: 0.555); LibreOffice rounds
    c("=PERCENTRANK.INC({13,12,11,8,4,3,2,1,1,1},8)", 0.666); // Excel docs: 0.666
    c("=PERCENTRANK.INC({13,12,11,8,4,3,2,1,1,1},5)", 0.583);
    c("=PERCENTRANK.INC({13,12,11,8,4,3,2,1,1,1},5,5)", 0.58333);
    e("=PERCENTRANK.INC({13,12,11,8,4,3,2,1,1,1},14)", "#N/A"); // Excel: outside the data is #N/A (LibreOffice: #VALUE!)
    e("=PERCENTRANK.INC({13,12,11,8,4,3,2,1,1,1},5,0)", "#NUM!");
    c("=PERCENTRANK.EXC({1,2,3,6,6,6,7,8,9},7)", 0.7);
    c("=PERCENTRANK.EXC({1,2,3,6,6,6,7,8,9},5.43)", 0.381);
    c("=PERCENTRANK.EXC({1,2,3,6,6,6,7,8,9},5.43,1)", 0.3); // Excel docs: 0.3
    c("=PERCENTRANK.EXC({1,2,3,6,6,6,7,8,9},1)", 0.1);
    c("=PERCENTRANK.INC({1,2,3},2.5,10)", 0.75);
    c("=PERCENTRANK({5},5)", 1.0);
    c("=MODE({5.6,4,4,3,2,4})", 4.0);
    c("=MODE.SNGL({1,2,2,3,3})", 2.0);
    c("=MODE.SNGL({3,3,2,2,1})", 3.0);
    e("=MODE.SNGL({1,2,3})", "#N/A"); // LibreOffice: #VALUE!
    c("=GEOMEAN(4,5,8,7,11,4,3)", 5.47698696965696);
    e("=GEOMEAN(4,0)", "#NUM!"); // Excel: values <= 0 are #NUM! (LibreOffice: 0)
    c("=HARMEAN(4,5,8,7,11,4,3)", 5.02837596206173);
    e("=HARMEAN(1,-1)", "#NUM!");
    c("=TRIMMEAN({4,5,6,7,2,3,4,5,1,2,3},0.2)", 3.77777777777778);
    c("=TRIMMEAN({4,5,6,7,2,3,4,5,1,2,3},0.5)", 3.71428571428571);
    e("=TRIMMEAN({1,2,3},1)", "#NUM!");
    c("=AVEDEV(4,5,6,7,5,4,3)", 1.02040816326531);
    c("=DEVSQ(4,5,8,7,11,4,3)", 48.0);
    c("=KURT(3,4,5,2,3,4,5,6,4,7)", -0.151799637208415);
    e("=KURT(1,2,3)", "#DIV/0!");
    c("=SKEW(3,4,5,2,3,4,5,6,4,7)", 0.359543071406798);
    c("=SKEW.P(3,4,5,2,3,4,5,6,4,7)", 0.3031933393541439); // not in LibreOffice; Excel docs: 0.303193
    e("=SKEW(1,1,1)", "#DIV/0!"); // Excel: sd 0 is #DIV/0!
    e("=SKEW(1,2)", "#DIV/0!");
    e("=SKEW.P(1)", "#DIV/0!");
    c("=AVEDEV(1e10+1,1e10+2,1e10+3)", 0.666666666666667);
    c("=KURT(1e9+1,1e9+2,1e9+3,1e9+7,1e9+4)", 1.12851561427159);
    c("=CORREL({3,2,4,5,6},{9,7,12,15,17})", 0.997054485501582);
    c("=PEARSON({9,7,5,3,1},{10,6,1,5,3})", 0.699378606180235);
    c("=RSQ({2,3,9,1,8,7,5},{6,5,11,7,5,4,4})", 0.0579501915708812);
    c("=SLOPE({2,3,9,1,8,7,5},{6,5,11,7,5,4,4})", 0.305555555555556);
    c("=INTERCEPT({2,3,9,1,8,7,5},{6,5,11,7,5,4,4})", 3.16666666666667);
    c("=STEYX({2,3,9,1,8,7,5},{6,5,11,7,5,4,4})", 3.30571895021004);
    c("=COVAR({3,2,4,5,6},{9,7,12,15,17})", 5.2);
    c("=COVARIANCE.P({3,2,4,5,6},{9,7,12,15,17})", 5.2);
    c("=COVARIANCE.S({2,4,8},{5,11,12})", 9.66666666666667);
    e("=COVARIANCE.S({2},{5})", "#DIV/0!"); // LibreOffice: #VALUE!
    e("=CORREL({1,2,3},{1,2})", "#N/A"); // Excel: different counts are #N/A
    e("=CORREL({1,1,1},{1,2,3})", "#DIV/0!");
    e("=SLOPE({1,2},{3,3})", "#DIV/0!");
    e("=STEYX({1,2},{3,4})", "#DIV/0!"); // Excel: fewer than 3 points (LibreOffice: #VALUE!)
    c("=FORECAST(30,{6,7,9,15,21},{20,28,31,38,40})", 10.6072530864198);
    c("=FORECAST.LINEAR(30,{6,7,9,15,21},{20,28,31,38,40})", 10.6072530864198);
    c("=CORREL({1,\"a\",3,4},{2,5,7,9})", 0.998625428903524);
    c("=SLOPE({1000000001,1000000002,1000000004},{1000000003,1000000005,1000000006})", 0.9285714285714286);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3}),1,1)", 2.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3}),1,2)", 1.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),2,1)", 0.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),2,2)", 0.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),3,1)", 1.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),3,2)", 0.0);
    e("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),4,1)", "#NUM!"); // Excel: F of an exact fit is #NUM! (LibreOffice: #N/A)
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),4,2)", 2.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),5,1)", 35.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),5,2)", 0.0);
    e("=INDEX(LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE),3,3)", "#REF!");
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),1,1)", 2.31034482758621);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),1,2)", 0.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),2,1)", 0.117781043286892);
    e("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),2,2)", "#N/A");
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),3,1)", 0.992263483642794);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),3,2)", 0.634270329256156);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),4,1)", 384.771428571429);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),4,2)", 3.0);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),5,1)", 154.793103448276);
    c("=INDEX(LINEST({1,9,5,7},{0,4,2,3},FALSE,TRUE),5,2)", 1.20689655172414);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),1,1)", -234.237164471202);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),1,2)", 2553.21066039154);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),1,3)", 12529.7681670868);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),1,4)", 27.6413873660203);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),1,5)", 52317.8305072914);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),2,1)", 13.2680114755004);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),2,4)", 5.42937404154532);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),2,5)", 12237.3616028624);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),3,1)", 0.99674799338451);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),3,2)", 970.578462928507);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),4,1)", 459.753674225392);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),4,2)", 6.0);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),5,1)", 1732393319.22925);
    c("=INDEX(LINEST({142000;144000;151000;150000;139000;169000;126000;142900;163000;169000;149000},{2310,2,2,20;2333,2,2,12;2356,3,1.5,33;2379,3,2,43;2402,2,3,53;2425,4,2,23;2448,2,1.5,99;2471,2,2,34;2494,3,3,23;2517,4,4,55;2540,2,3,22},TRUE,TRUE),5,2)", 5652135.31620398);
    c("=ROUND(INDEX(LINEST({1;2;3;4},{1,2;2,4;3,6;4,8.5},TRUE,TRUE),1,1),12)", 0.0); // exactly 0 (LibreOffice: -5.6e-16)
    c("=INDEX(LINEST({1;2;3;4},{1,2;2,4;3,6;4,8},TRUE,TRUE),1,1)", 0.0); // Excel leaves out the collinear x2 (coefficient 0); LibreOffice: #VALUE!
    c("=INDEX(LINEST({1;2;3;4},{1,2;2,4;3,6;4,8},TRUE,TRUE),1,2)", 1.0);
    c("=INDEX(LINEST({1;2;3;4},{1,2;2,4;3,6;4,8},TRUE,TRUE),2,1)", 0.0);
    c("=INDEX(LINEST({1;2;3;4},{1,2;2,4;3,6;4,8},TRUE,TRUE),4,2)", 2.0);
    c("=INDEX(LINEST({1,2,4},{1,2,3},TRUE,TRUE),4,1)", 27.0);
    e("=INDEX(LINEST({1,2,3},{1,2,3},TRUE,TRUE),4,1)", "#NUM!");
    c("=INDEX(LINEST({1,2,3},{1,2,3},TRUE,TRUE),2,1)", 0.0);
    c("=INDEX(LINEST({1,3},{1,2},TRUE,TRUE),2,1)", 0.0);
    c("=INDEX(LINEST({1,3},{1,2},TRUE,TRUE),3,2)", 0.0);
    e("=INDEX(LINEST({1,3},{1,2},TRUE,TRUE),4,1)", "#NUM!");
    c("=INDEX(LINEST({1,3},{1,2},TRUE,TRUE),4,2)", 0.0);
    c("=INDEX(LINEST({5,5,5},{1,2,3},TRUE,TRUE),3,1)", 1.0);
    c("=INDEX(LINEST({3,5,8,9}),1,1)", 2.1);
    c("=INDEX(LINEST({3,5,8,9}),1,2)", 1.0);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},TRUE,TRUE),1,1)", 1.46327562811618);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},TRUE,TRUE),1,2)", 495.304770158729);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},TRUE,TRUE),2,1)", 0.00263340289142511);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},TRUE,TRUE),2,2)", 0.0358342824357183);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},TRUE,TRUE),3,1)", 0.999808619775818);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},TRUE,TRUE),4,1)", 20896.8010994196);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},TRUE,TRUE),5,2)", 0.000485436755199628);
    c("=INDEX(LOGEST({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},FALSE),1,1)", 2.30039276374379);
    e("=INDEX(LOGEST({1,-2}),1,1)", "#NUM!");
    c("=INDEX(TREND({133890,135000,135790,137300,138130,139100,139900,141120,141890,143230,144000,145290},{1,2,3,4,5,6,7,8,9,10,11,12},{13,14,15,16,17}),1,1)", 146171.515151515);
    c("=INDEX(TREND({133890,135000,135790,137300,138130,139100,139900,141120,141890,143230,144000,145290},{1,2,3,4,5,6,7,8,9,10,11,12},{13,14,15,16,17}),1,5)", 150244.242424242);
    c("=INDEX(TREND({1,9,5,7}),1,3)", 6.2);
    c("=INDEX(TREND({1,9,5,7},{0,4,2,3},{5;6},FALSE),2,1)", 13.8620689655172);
    c("=INDEX(TREND({1;2;3;4},{1,2;2,4.5;3,6;4,8.5},{5,10;6,11}),2,1)", 6.0);
    c("=INDEX(GROWTH({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},{17,18}),1,1)", 320196.718363474);
    c("=INDEX(GROWTH({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},{17,18}),1,2)", 468536.05418405);
    c("=INDEX(GROWTH({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16}),1,3)", 69841.3008562177);
    c("=INDEX(GROWTH({33100,47300,69000,102000,150000,220000},{11,12,13,14,15,16},{17,18},FALSE),1,1)", 1414600.72828845);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{70,79,89}),1,1)", 1.0);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{70,79,89}),2,1)", 2.0);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{70,79,89}),3,1)", 4.0);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{70,79,89}),4,1)", 2.0);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{89,70,79}),1,1)", 4.0);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{89,70,79}),2,1)", 1.0);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{89,70,79}),3,1)", 2.0);
    c("=INDEX(FREQUENCY({79,85,78,85,50,81,95,88,97},{89,70,79}),4,1)", 2.0);
    c("=ROWS(FREQUENCY({1,2,3},{2,2}))", 3.0);
    c("=INDEX(FREQUENCY({1,2,3},{2,2}),2,1)", 0.0);
    c("=INDEX(MODE.MULT({1,2,3,4,3,2,1,2,3}),1,1)", 2.0);
    c("=INDEX(MODE.MULT({1,2,3,4,3,2,1,2,3}),2,1)", 3.0);
    c("=ROWS(MODE.MULT({1,2,3,4,3,2,1,2,3}))", 2.0);
    done();
}


/// Ranges skip text, TRUE / FALSE and empty cells; arguments typed in the formula are converted; the A functions count text as 0
/// and TRUE as 1 in ranges.
#[test]
fn values_in_ranges_and_arguments() {
    let s = sheet(&[
        ("A1", "10"), ("A2", "abc"), ("A3", "TRUE"), ("A4", "20"), ("A6", "30"), ("B1", "=AVERAGEA(A1:A6)"), ("B2", "=MAXA(A2:A3)"),
        ("B3", "=MINA(A1:A6)"), ("B4", "=VARA(A1:A6)"), ("B5", "=STDEVPA(A1:A6)"), ("B6", "=GEOMEAN(A1:A6)"), ("B7", "=LARGE(A1:A6,2)"),
        ("B8", "=SKEW(A1:A6,5)"), ("B9", "=AVERAGEA(A2)"), ("B10", "=GEOMEAN(A1,A2)"), ("B11", "=GEOMEAN(10,\"abc\")"),
        ("B12", "=MODE(A1:A6,A1)"), ("B13", "=PERCENTILE(A1:A6,0.5)"), ("B14", "=AVERAGEA(A1:A6,TRUE)"), ("C1", "=1/0"),
        ("B15", "=KURT(A1:A6,C1)"), ("B16", "=MAXA(A5)"), ("B17", "=COUNTUNIQUE(A1:A6,10,\"ABC\")"), ("B18", "=COUNTUNIQUE(A5)"),
    ]);
    assert_eq!(shown(&s, "B1"), "12.2"); // (10 + 0 + 1 + 20 + 30) / 5
    assert_eq!(shown(&s, "B2"), "1");
    assert_eq!(shown(&s, "B3"), "0");
    assert!((number(&s, "B4") - 164.2).abs() < 1e-9);
    assert!((number(&s, "B5") - 131.36f64.sqrt()).abs() < 1e-12);
    assert!((number(&s, "B6") - 6000f64.cbrt()).abs() < 1e-12);
    assert_eq!(shown(&s, "B7"), "20");
    assert!((number(&s, "B8") - 0.4815630484492699).abs() < 1e-12); // 10, 20, 30 and 5
    assert_eq!(shown(&s, "B9"), "0");
    assert_eq!(shown(&s, "B10"), "10"); // text in a referenced cell is left out
    assert_eq!(shown(&s, "B11"), "#VALUE!"); // text typed in the formula is not a number
    assert_eq!(shown(&s, "B12"), "10");
    assert_eq!(shown(&s, "B13"), "20");
    assert_eq!(shown(&s, "B14"), "10.33333333");
    assert_eq!(shown(&s, "B15"), "#DIV/0!");
    assert_eq!(shown(&s, "B16"), "0");
    assert_eq!(shown(&s, "B17"), "6"); // 10, abc, TRUE, 20, 30, ABC (text with case)
    assert_eq!(shown(&s, "B18"), "0");
}

#[test]
fn ranks_ifs_and_spills() {
    let s = sheet(&[
        ("A1", "7"), ("A2", "3.5"), ("A3", "3.5"), ("A4", "1"), ("A5", "2"), ("B1", "=RANK.EQ(A1:A5,A1:A5)"), ("C1", "=RANK.AVG(A1:A5,A1:A5,1)"),
        ("D1", "=FREQUENCY(A1:A5,{2,4})"), ("E1", "=MODE.MULT(1,2,2,3,3)"), ("F1", "=LARGE(A1:A5,{1;2;3})"),
        ("G1", "=LINEST({1,9,5,7},{0,4,2,3},TRUE,TRUE)"), ("J1", "=TREND({1,9,5,7},{0,4,2,3},{10;11})"),
        ("K1", "=NORM.S.DIST(A4:A5,TRUE)"), ("L1", "=_XLFN.NORM.S.DIST(A4:A5,TRUE)"), ("M1", "=_xlfn.T.DIST.2T(2,{1,2})"),
        ("H8", "=MAXIFS(A1:A5,A1:A5,\"<5\")"), ("H9", "=MINIFS(A1:A5,A1:A5,\">1\",A1:A5,\"<>3.5\")"), ("H10", "=MAXIFS(A1:A5,A1:A5,\">100\")"),
        ("H11", "=MAXIFS(A1:A5,A1:A4,\">1\")"), ("H12", "=PERCENTRANK.INC(A1:A5,{1,7})"),
    ]);
    let col = |c: &str| (1..=5).map(|r| shown(&s, &format!("{c}{r}"))).collect::<Vec<_>>().join(" ");
    assert_eq!(col("B"), "1 2 2 5 4");
    assert_eq!(col("C"), "5 3.5 3.5 1 2");
    assert_eq!(col("D"), "2 2 1  ");
    assert_eq!(col("E"), "2 3   ");
    assert_eq!(col("F"), "7 3.5 3.5  ");
    assert_eq!([shown(&s, "G1"), shown(&s, "H1"), shown(&s, "G4"), shown(&s, "H4"), shown(&s, "G5"), shown(&s, "I3")].join(" "), "2 1 #NUM! 2 35 ");
    assert_eq!(col("J"), "21 23   ");
    assert_eq!(col("K"), "0.8413447461 0.9772498681   ");
    assert_eq!(col("L"), col("K"));
    assert_eq!([shown(&s, "M1"), shown(&s, "N1")].join(" "), "0.2951672353 0.1835034191");
    assert_eq!(shown(&s, "H8"), "3.5");
    assert_eq!(shown(&s, "H9"), "2");
    assert_eq!(shown(&s, "H10"), "0");
    assert_eq!(shown(&s, "H11"), "#VALUE!");
    assert_eq!([shown(&s, "H12"), shown(&s, "I12")].join(" "), "0 1");
}

#[test]
fn subtotal_and_aggregate() {
    let mut s = Sheet::new();
    // A filter on column A that shows only "x" rows; row 1 is the header.
    s.filter = Some(documents_core::AutoFilter { row: 0, c1: 0, c2: 1, cols: vec![(0, vec!["x".into()])], color_cols: vec![], ..Default::default() });
    for (a, v) in [
        ("A1", "kind"), ("B1", "n"), ("A2", "x"), ("B2", "10"), ("A3", "y"), ("B3", "20"), ("A4", "x"), ("B4", "30"),
        ("A5", "x"), ("B5", "=SUBTOTAL(9,B2:B4)"), ("A6", "x"), ("B6", "=1/0"), ("A7", "x"), ("B7", "5"),
        ("D1", "=SUBTOTAL(9,B2:B5)"), ("D2", "=SUBTOTAL(109,B2:B4)"), ("D3", "=SUBTOTAL(1,B2:B4,B7)"), ("D4", "=SUBTOTAL(3,A2:A7)"),
        ("D5", "=SUBTOTAL(9,B2:B7)"), ("D6", "=AGGREGATE(9,6,B2:B7)"), ("D7", "=AGGREGATE(9,7,B2:B7)"), ("D8", "=AGGREGATE(9,4,B2:B5)"),
        ("D9", "=AGGREGATE(14,6,B2:B7,2)"), ("D10", "=AGGREGATE(14,6,B2:B7,{1,2})"), ("D11", "=AGGREGATE(4,3,B2:B7)"),
        ("D12", "=AGGREGATE(12,6,B2:B4,B7)"), ("D13", "=AGGREGATE(16,6,B2:B7,0.5)"), ("D14", "=AGGREGATE(20,6,B2:B7)"),
        ("D15", "=AGGREGATE(9,8,B2:B7)"), ("D16", "=SUBTOTAL(12,B2:B4)"), ("D17", "=SUBTOTAL({9,2},B2:B4)"), ("D18", "=AGGREGATE(2,0,B2:B7)"),
        ("D19", "=AGGREGATE(14,6,B2:B7)"), ("D20", "=AGGREGATE(13,6,B2:B4,B2)"), ("D21", "=SUBTOTAL(9,{1,2,3})"),
    ] {
        let (r, c) = parse_ref(a).unwrap();
        s.set(r, c, v);
    }
    assert_eq!(shown(&s, "D1"), "40"); // row 3 is filtered out, B5 is a subtotal
    assert_eq!(shown(&s, "D2"), "40");
    assert_eq!(shown(&s, "D3"), "15"); // (10 + 30 + 5) / 3
    assert_eq!(shown(&s, "D4"), "5");
    assert_eq!(shown(&s, "D5"), "#DIV/0!");
    assert_eq!(shown(&s, "D6"), "105"); // errors left out; hidden rows and the subtotal kept: 10 + 20 + 30 + 40 + 5
    assert_eq!(shown(&s, "D7"), "85");
    assert_eq!(shown(&s, "D8"), "100"); // option 4 ignores nothing: 10 + 20 + 30 + 40
    assert_eq!(shown(&s, "D9"), "30");
    assert_eq!([shown(&s, "D10"), shown(&s, "E10")].join(" "), "40 30");
    assert_eq!(shown(&s, "D11"), "30");
    assert_eq!(shown(&s, "D12"), "15");
    assert_eq!(shown(&s, "D13"), "20");
    assert_eq!(shown(&s, "D14"), "#VALUE!");
    assert_eq!(shown(&s, "D15"), "#VALUE!");
    assert_eq!(shown(&s, "D16"), "#VALUE!");
    assert_eq!([shown(&s, "D17"), shown(&s, "E17")].join(" "), "40 2");
    assert_eq!(shown(&s, "D18"), "4");
    assert_eq!(shown(&s, "D19"), "#VALUE!");
    assert_eq!(shown(&s, "D20"), "10");
    assert_eq!(shown(&s, "D21"), "6");
}

#[test]
fn errors_and_missing_arguments() {
    for (f, want) in [
        ("=NORM.DIST(1/0,0,1,TRUE)", "#DIV/0!"), ("=NORM.DIST(\"a\",0,1,TRUE)", "#VALUE!"), ("=NORM.DIST(\"1\",0,1,TRUE)", "0.8413447461"),
        ("=NORM.DIST(1,0,1)", "#ERR!"), ("=T.DIST(1,2,\"x\")", "#VALUE!"), ("=CORREL(1/0,{1})", "#DIV/0!"),
        ("=LARGE({1,2,3},\"a\")", "#VALUE!"), ("=TRIMMEAN({1,2,3},-0.1)", "#NUM!"), ("=FISHER(-1)", "#NUM!"),
        ("=GAMMA(-2)", "#NUM!"), ("=GAMMA(172)", "#NUM!"), ("=BINOM.INV(10,2,0.5)", "#NUM!"), ("=HYPGEOM.DIST(1,4,8,3,TRUE)", "#NUM!"),
        ("=LINEST({1,2,3},{1,2})", "#REF!"), ("=LINEST({1,\"a\",3})", "#VALUE!"), ("=TREND({1,2,3},{1,2,3},{4,\"x\"})", "#VALUE!"),
        ("=TREND({1;2;3},{1,2;2,3;3,5},{4,5,6})", "#REF!"), ("=SUBTOTAL(9)", "#ERR!"), ("=RANK(1)", "#ERR!"), ("=FREQUENCY({1,2})", "#ERR!"),
        ("=Z.TEST({1},2)", "#DIV/0!"), ("=Z.TEST({1,2},2,0)", "#NUM!"), ("=PROB({1,2},{0.5,0.5},1,0)", "0"), ("=FORECAST({1,2},{1,2},{3,4})", "-1"),
        ("=MAXIFS({1,2},{1,2})", "#ERR!"), ("=AVERAGE(TRUE,\"3\")", "2"), ("=MAX(\"5\",1)", "5"), ("=MIN(\"x\",1)", "#VALUE!"),
        ("=MEDIAN(1,FALSE,\"7\")", "1"), ("=VAR.S(1,TRUE,4)", "3"), ("=STDEV.P(2,4)", "1"), ("=AVERAGE()", "#DIV/0!"), ("=MAX()", "0"), ("=COUNTUNIQUE(1,1,\"1\",TRUE)", "3"), ("=COUNTUNIQUE({1,2;2,3},1/0)", "#DIV/0!"),
    ] {
        assert_eq!(one(f), want, "{f}");
    }
}
#[test]
fn regression_more() {
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),1,1)", 0.171772428884026);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),1,2)", 1.72866520787746);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),1,3)", 0.653172866520785);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),2,1)", 0.644516716207501);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),2,2)", 0.744223799199228);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),2,3)", 1.7956361518674);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),3,1)", 0.852073801472051);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),3,2)", 1.90157138750937);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),4,1)", 8.64019162884519);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),5,1)", 62.4854121079505);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},FALSE,TRUE),1,1)", 0.211042944785276);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},FALSE,TRUE),1,2)", 1.83926380368098);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},FALSE,TRUE),2,1)", 0.562286254821352);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},FALSE,TRUE),3,1)", 0.97139802937349);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},FALSE,TRUE),4,1)", 67.9252518687033);
    c("=INDEX(LINEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},FALSE,TRUE),4,2)", 4.0);
    c("=INDEX(TREND({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},{7,8;6,9}),1,2)", 16.0284463894967);
    c("=INDEX(TREND({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5}),1,4)", 8.08315098468271);
    c("=INDEX(LOGEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),1,1)", 0.978802742605947);
    c("=INDEX(LOGEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),1,3)", 2.40853443272552);
    c("=INDEX(LOGEST({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},TRUE,TRUE),2,3)", 0.270795575359175);
    c("=INDEX(GROWTH({3,5,4,9,12,11},{1,2,3,4,5,6;2,1,4,3,7,5},{7;6}),1,1)", 17.7137074359397);
    c("=INDEX(GROWTH({3;5;4;9;12;11},{1;2;3;4;5;6},{7,8;9,10}),2,2)", 40.7409900940552);
    c("=T.TEST({1,2,\"a\",4,5},{2,4,6,8,9},2,2)", 0.135262009466747);
    c("=T.TEST({1,2,3,4,5},{2,4,6,8,9},1,1)", 0.00431789630377576);
    c("=PEARSON({1,2,3},{3,1,2})", -0.5);
    e("=INDEX(LINEST({2,4,5,9,11,15,16}),2,2)", "#REF!");
    c("=INDEX(LINEST({2;4;5;9;11;15;16},{1;2;3;4;5;6;7}^{1,2,3},TRUE,TRUE),1,1)", -0.0833333333333333);
    c("=INDEX(LINEST({2;4;5;9;11;15;16},{1;2;3;4;5;6;7}^{1,2,3},TRUE,TRUE),2,4)", 2.32773867668576);
    c("=INDEX(LINEST({2;4;5;9;11;15;16},{1;2;3;4;5;6;7}^{1,2,3},TRUE,TRUE),4,1)", 91.7407407407407);
    done();
}


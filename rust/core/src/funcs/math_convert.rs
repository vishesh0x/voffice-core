//! CONVERT: Excel's units (names are case-sensitive), with the metric prefixes on the units Excel allows them on and the binary
//! prefixes (ki, Mi...) on bit and byte.

use super::super::base::err;
use crate::parser::R;

/// What a unit measures.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Mass,
    Distance,
    Time,
    Pressure,
    Force,
    Energy,
    Power,
    Magnetism,
    Temperature,
    Volume,
    Area,
    Information,
    Speed,
}

use Kind::*;

/// Prefixes a unit takes: none, metric ones (the number is the power the prefix is raised to: 2 for m2, 3 for m3), or metric and
/// binary ones.
const NO: u8 = 0;
const P1: u8 = 1;
const P2: u8 = 2;
const P3: u8 = 3;
const PB: u8 = 4;

const IN: f64 = 0.0254;
const PICA: f64 = 0.0254 / 72.0;
const LY: f64 = 9_460_730_472_580_800.0;
const MI: f64 = 1609.344;
const NMI: f64 = 1852.0;
const LBF: f64 = 4.4482216152605;

/// Unit, kind, size in the kind's base unit (g, m, s, Pa, N, J, W, T, K, m3, m2, bit, m/s), prefixes.
const UNITS: &[(&str, Kind, f64, u8)] = &[
    ("g", Mass, 1.0, P1),
    ("sg", Mass, LBF / 0.3048 * 1000.0, NO),
    ("lbm", Mass, 453.59237, NO),
    ("u", Mass, 1.660538782e-24, P1),
    ("ozm", Mass, 453.59237 / 16.0, NO),
    ("grain", Mass, 0.06479891, NO),
    ("cwt", Mass, 45359.237, NO),
    ("shweight", Mass, 45359.237, NO),
    ("uk_cwt", Mass, 50802.34544, NO),
    ("lcwt", Mass, 50802.34544, NO),
    ("hweight", Mass, 50802.34544, NO),
    ("stone", Mass, 6350.29318, NO),
    ("ton", Mass, 907184.74, NO),
    ("uk_ton", Mass, 1016046.9088, NO),
    ("LTON", Mass, 1016046.9088, NO),
    ("brton", Mass, 1016046.9088, NO),
    ("m", Distance, 1.0, P1),
    ("mi", Distance, MI, NO),
    ("Nmi", Distance, NMI, NO),
    ("in", Distance, IN, NO),
    ("ft", Distance, 0.3048, NO),
    ("yd", Distance, 0.9144, NO),
    ("ang", Distance, 1e-10, P1),
    ("ell", Distance, 1.143, NO),
    ("ly", Distance, LY, NO),
    ("parsec", Distance, 3.085_677_581_281_55e16, NO),
    ("pc", Distance, 3.085_677_581_281_55e16, NO),
    ("Picapt", Distance, PICA, NO),
    ("Pica", Distance, PICA, NO),
    ("pica", Distance, IN / 6.0, NO),
    ("survey_mi", Distance, 5280.0 * 1200.0 / 3937.0, NO),
    ("yr", Time, 365.25 * 86400.0, NO),
    ("day", Time, 86400.0, NO),
    ("d", Time, 86400.0, NO),
    ("hr", Time, 3600.0, NO),
    ("mn", Time, 60.0, NO),
    ("min", Time, 60.0, NO),
    ("sec", Time, 1.0, P1),
    ("s", Time, 1.0, P1),
    ("Pa", Pressure, 1.0, P1),
    ("p", Pressure, 1.0, P1),
    ("atm", Pressure, 101325.0, P1),
    ("at", Pressure, 101325.0, P1),
    ("mmHg", Pressure, 101325.0 / 760.0, P1),
    ("psi", Pressure, LBF / (IN * IN), NO),
    ("Torr", Pressure, 101325.0 / 760.0, NO),
    ("N", Force, 1.0, P1),
    ("dyn", Force, 1e-5, P1),
    ("dy", Force, 1e-5, P1),
    ("lbf", Force, LBF, NO),
    ("pond", Force, 0.00980665, P1),
    ("J", Energy, 1.0, P1),
    ("e", Energy, 1e-7, P1),
    ("c", Energy, 4.184, P1),
    ("cal", Energy, 4.1868, P1),
    ("eV", Energy, 1.602176487e-19, P1),
    ("ev", Energy, 1.602176487e-19, P1),
    ("HPh", Energy, 550.0 * 0.3048 * LBF * 3600.0, NO),
    ("hh", Energy, 550.0 * 0.3048 * LBF * 3600.0, NO),
    ("Wh", Energy, 3600.0, P1),
    ("wh", Energy, 3600.0, P1),
    ("flb", Energy, 0.3048 * LBF, NO),
    ("BTU", Energy, 1055.05585262, NO),
    ("btu", Energy, 1055.05585262, NO),
    ("HP", Power, 550.0 * 0.3048 * LBF, NO),
    ("h", Power, 550.0 * 0.3048 * LBF, NO),
    ("PS", Power, 735.49875, NO),
    ("W", Power, 1.0, P1),
    ("w", Power, 1.0, P1),
    ("T", Magnetism, 1.0, P1),
    ("ga", Magnetism, 1e-4, P1),
    ("C", Temperature, 0.0, NO),
    ("cel", Temperature, 0.0, NO),
    ("F", Temperature, 0.0, NO),
    ("fah", Temperature, 0.0, NO),
    ("K", Temperature, 1.0, P1),
    ("kel", Temperature, 1.0, P1),
    ("Rank", Temperature, 0.0, NO),
    ("Reau", Temperature, 0.0, NO),
    ("tsp", Volume, 4.92892159375e-6, NO),
    ("tspm", Volume, 5e-6, NO),
    ("tbs", Volume, 1.478676478125e-5, NO),
    ("oz", Volume, 2.95735295625e-5, NO),
    ("cup", Volume, 2.365882365e-4, NO),
    ("pt", Volume, 4.73176473e-4, NO),
    ("us_pt", Volume, 4.73176473e-4, NO),
    ("uk_pt", Volume, 5.6826125e-4, NO),
    ("qt", Volume, 9.46352946e-4, NO),
    ("uk_qt", Volume, 1.1365225e-3, NO),
    ("gal", Volume, 3.785411784e-3, NO),
    ("uk_gal", Volume, 4.54609e-3, NO),
    ("l", Volume, 1e-3, P1),
    ("L", Volume, 1e-3, P1),
    ("lt", Volume, 1e-3, P1),
    ("ang3", Volume, 1e-30, P3),
    ("ang^3", Volume, 1e-30, P3),
    ("barrel", Volume, 0.158987294928, NO),
    ("bushel", Volume, 0.03523907016688, NO),
    ("ft3", Volume, 0.3048 * 0.3048 * 0.3048, NO),
    ("ft^3", Volume, 0.3048 * 0.3048 * 0.3048, NO),
    ("in3", Volume, IN * IN * IN, NO),
    ("in^3", Volume, IN * IN * IN, NO),
    ("ly3", Volume, LY * LY * LY, NO),
    ("ly^3", Volume, LY * LY * LY, NO),
    ("m3", Volume, 1.0, P3),
    ("m^3", Volume, 1.0, P3),
    ("mi3", Volume, MI * MI * MI, NO),
    ("mi^3", Volume, MI * MI * MI, NO),
    ("yd3", Volume, 0.9144 * 0.9144 * 0.9144, NO),
    ("yd^3", Volume, 0.9144 * 0.9144 * 0.9144, NO),
    ("Nmi3", Volume, NMI * NMI * NMI, NO),
    ("Nmi^3", Volume, NMI * NMI * NMI, NO),
    ("Picapt3", Volume, PICA * PICA * PICA, NO),
    ("Picapt^3", Volume, PICA * PICA * PICA, NO),
    ("Pica3", Volume, PICA * PICA * PICA, NO),
    ("Pica^3", Volume, PICA * PICA * PICA, NO),
    ("GRT", Volume, 2.8316846592, NO),
    ("regton", Volume, 2.8316846592, NO),
    ("MTON", Volume, 1.13267386368, NO),
    ("uk_acre", Area, 4046.8564224, NO),
    ("us_acre", Area, 4046.87260987425, NO),
    ("ang2", Area, 1e-20, P2),
    ("ang^2", Area, 1e-20, P2),
    ("ar", Area, 100.0, P1),
    ("ft2", Area, 0.3048 * 0.3048, NO),
    ("ft^2", Area, 0.3048 * 0.3048, NO),
    ("ha", Area, 10000.0, NO),
    ("in2", Area, IN * IN, NO),
    ("in^2", Area, IN * IN, NO),
    ("ly2", Area, LY * LY, NO),
    ("ly^2", Area, LY * LY, NO),
    ("m2", Area, 1.0, P2),
    ("m^2", Area, 1.0, P2),
    ("Morgen", Area, 2500.0, NO),
    ("mi2", Area, MI * MI, NO),
    ("mi^2", Area, MI * MI, NO),
    ("Nmi2", Area, NMI * NMI, NO),
    ("Nmi^2", Area, NMI * NMI, NO),
    ("Picapt2", Area, PICA * PICA, NO),
    ("Picapt^2", Area, PICA * PICA, NO),
    ("Pica2", Area, PICA * PICA, NO),
    ("Pica^2", Area, PICA * PICA, NO),
    ("yd2", Area, 0.9144 * 0.9144, NO),
    ("yd^2", Area, 0.9144 * 0.9144, NO),
    ("bit", Information, 1.0, PB),
    ("byte", Information, 8.0, PB),
    ("admkn", Speed, 1853.184 / 3600.0, NO),
    ("kn", Speed, NMI / 3600.0, NO),
    ("m/h", Speed, 1.0 / 3600.0, P1),
    ("m/hr", Speed, 1.0 / 3600.0, P1),
    ("m/s", Speed, 1.0, P1),
    ("m/sec", Speed, 1.0, P1),
    ("mph", Speed, MI / 3600.0, NO),
];

const METRIC: &[(&str, f64)] = &[
    ("da", 1e1),
    ("Y", 1e24),
    ("Z", 1e21),
    ("E", 1e18),
    ("P", 1e15),
    ("T", 1e12),
    ("G", 1e9),
    ("M", 1e6),
    ("k", 1e3),
    ("h", 1e2),
    ("d", 1e-1),
    ("c", 1e-2),
    ("m", 1e-3),
    ("u", 1e-6),
    ("n", 1e-9),
    ("p", 1e-12),
    ("f", 1e-15),
    ("a", 1e-18),
    ("z", 1e-21),
    ("y", 1e-24),
];

const BINARY: &[(&str, f64)] = &[
    ("Yi", 1_208_925_819_614_629_174_706_176.0),
    ("Zi", 1_180_591_620_717_411_303_424.0),
    ("Ei", 1_152_921_504_606_846_976.0),
    ("Pi", 1_125_899_906_842_624.0),
    ("Ti", 1_099_511_627_776.0),
    ("Gi", 1_073_741_824.0),
    ("Mi", 1_048_576.0),
    ("ki", 1024.0),
];

/// A unit's kind, its name without prefix and its size (with the prefix applied).
fn unit(name: &str) -> Option<(Kind, &'static str, f64)> {
    if let Some(&(n, k, f, _)) = UNITS.iter().find(|u| u.0 == name) {
        return Some((k, n, f));
    }
    for &(pre, mult) in BINARY {
        if let Some(rest) = name.strip_prefix(pre) {
            if let Some(&(n, k, f, PB)) = UNITS.iter().find(|u| u.0 == rest) {
                return Some((k, n, f * mult));
            }
        }
    }
    for &(pre, mult) in METRIC {
        if let Some(rest) = name.strip_prefix(pre) {
            if let Some(&(n, k, f, p)) = UNITS.iter().find(|u| u.0 == rest && u.3 != NO) {
                let pw = if p == PB { 1 } else { p as i32 };
                return Some((k, n, f * mult.powi(pw)));
            }
        }
    }
    None
}

/// Kelvin from a temperature in `unit` (C, F, K, Rank or Reau, by any of their names); `f` is the size of K with its prefix.
fn to_kelvin(x: f64, unit: &str, f: f64) -> f64 {
    match unit {
        "C" | "cel" => x + 273.15,
        "F" | "fah" => (x - 32.0) * 5.0 / 9.0 + 273.15,
        "Rank" => x * 5.0 / 9.0,
        "Reau" => x * 1.25 + 273.15,
        _ => x * f,
    }
}

fn from_kelvin(k: f64, unit: &str, f: f64) -> f64 {
    match unit {
        "C" | "cel" => k - 273.15,
        "F" | "fah" => (k - 273.15) * 9.0 / 5.0 + 32.0,
        "Rank" => k * 9.0 / 5.0,
        "Reau" => (k - 273.15) / 1.25,
        _ => k / f,
    }
}

/// CONVERT(x, from, to): #N/A for an unknown unit or two units of different kinds.
pub(super) fn convert(x: f64, from: &str, to: &str) -> R<f64> {
    let (Some((k1, n1, f1)), Some((k2, n2, f2))) = (unit(from), unit(to)) else { return err("#N/A") };
    if k1 != k2 {
        return err("#N/A");
    }
    if k1 == Temperature {
        return Ok(from_kelvin(to_kelvin(x, n1, f1), n2, f2));
    }
    Ok(x * f1 / f2)
}

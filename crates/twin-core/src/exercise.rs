//! Open exercise card. These are source declarations only, with no answer oracle.
use crate::*;
use anyhow::{Result, ensure};

pub const CARD: [(&str, usize); 6] = [
    (
        "e56d32298904d68eb3daf9126f67ac181c2b59fcaf9eea15a9b76a94cc97af76",
        93,
    ),
    (
        "9be5d0e91aae7f87d03b347f7f60b407d82136a6b77a0d48f4a3b0cffa267951",
        50,
    ),
    (
        "0aaefd56968f3aa2e36adb1cb68fef2f3ea75256d2d16fdc70b5d8fcb27e5a40",
        129,
    ),
    (
        "df34a1b4fcd5dd2f24fec85d41c245dc8abc5c73d3f618ad771e094ca6139c81",
        103,
    ),
    (
        "8436877551ef6b59bae2c242c0914ca470e60266ce1d0dd17dcec0847d4c6ad5",
        161,
    ),
    (
        "5a8fc7346e6d00e1f93ea4f5f922ec6417a2d4cb9e32dec1b7162adf00ae7a68",
        130,
    ),
];
pub fn original() -> Sources {
    use Role::*;
    [
        (
            D1,
            include_bytes!("../../../examples/orders/d1.csv").to_vec(),
        ),
        (
            F1,
            include_bytes!("../../../examples/orders/f1.csv").to_vec(),
        ),
        (
            I1,
            include_bytes!("../../../examples/orders/i1.csv").to_vec(),
        ),
        (
            L1,
            include_bytes!("../../../examples/orders/l1.csv").to_vec(),
        ),
        (
            O1,
            include_bytes!("../../../examples/orders/o1.csv").to_vec(),
        ),
        (
            W1,
            include_bytes!("../../../examples/orders/w1.csv").to_vec(),
        ),
    ]
    .into()
}
/// Large reference workload is opt-in and excluded from the quick suite.
pub const F25: u16 = 2501;
pub const F25_O1: &str = "e54647a33a27b9d3339cfc3b63a0e4d53d5afedc6519934b77f68fd5e29b843c";
pub const VARIANTS: &[u16] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 13, 18, 19, 20, 201, 21, 212, 22, 23, 24, 241, 25, 26, 261, 27,
];
pub fn example(n: u16) -> Result<Sources> {
    use Role::*;
    ensure!(
        n == F25 || VARIANTS.contains(&n),
        "unknown public example X{n}"
    );
    if n == 10 {
        let subset: Sources = [
            (
                I1,
                include_bytes!("../../../examples/orders/i1.csv").to_vec(),
            ),
            (
                L1,
                include_bytes!("../../../examples/orders/l1.csv").to_vec(),
            ),
        ]
        .into();
        for (&r, b) in &subset {
            let (hash, size) = CARD[r as usize];
            ensure!(
                b.len() == size && digest(b) == hash,
                "limited source differs"
            );
        }
        return Ok(subset);
    }
    let mut files = original();
    for (r, (checksum, length)) in Role::ALL.into_iter().zip(CARD) {
        ensure!(
            files[&r].len() == length && digest(&files[&r]) == checksum,
            "installed teaching files do not match exercise card"
        );
    }
    let l = "ADC1,P,L,Shop,A,A1,10:00:00\n";
    let w = "ADC1,P,Shop,A,A1,WA,09:45:00,10:30:00\n";
    let ov = "Obs1,E1,ADC1,P,L,inbound,W,198.51.100.20,51000,192.0.2.10,443,TCP,09:00:00\n";
    let ow = ov.replace("ADC1,P,L", "?,?,?");
    let oc = ov.replace(",443,", ",444,");
    let mk = |role: Role, body: String| format!("{}\n{body}", role.header()).into_bytes();
    let wb = w.replace(",A,A1,WA,", ",B,B1,WB,");
    match n {
        F25 => {
            use std::io::Write;
            let mut seq = Vec::with_capacity(26_213_895);
            writeln!(seq, "{}", O1.header())?;
            let suffix = ov.strip_prefix("Obs1,E1").expect("reference row");
            for j in 1..=65535 {
                write!(seq, "Obs1,E{j:05}")?;
                seq.resize(seq.len() + if j == 65535 { 130 } else { 321 }, b'x');
                seq.extend_from_slice(suffix.as_bytes());
            }
            ensure!(
                seq.len() == 26_213_895 && digest(&seq) == F25_O1,
                "large exercise differs from independent card"
            );
            files.insert(O1, seq);
        }
        2 => {
            files.insert(W1, mk(W1, w.into()));
        }
        3 => {
            files.remove(&D1);
        }
        4 => {
            files.remove(&L1);
        }
        5 | 13 | 22 => {
            files.insert(L1, mk(L1, String::new()));
        }
        6 => {
            files.insert(L1, mk(L1, l.into()));
        }
        7 => {
            files.insert(O1, mk(O1, ow));
        }
        8 => {
            files.remove(&W1);
        }
        12 | 21 => {
            files.insert(L1, mk(L1, l.repeat(2)));
        }
        18 | 212 => files.get_mut(&L1).unwrap().extend(b"bad\n"),
        19 => {
            files.insert(O1, mk(O1, ow.repeat(2)));
        }
        20 => {
            files.insert(O1, mk(O1, oc));
        }
        201 => {
            files.insert(O1, mk(O1, oc + &ov.replace("E1", "E2")));
        }
        23 => {
            files.insert(L1, mk(L1, l.to_owned() + &l.replace(",A,", ",B,")));
            files.insert(W1, mk(W1, w.to_owned() + &wb.replace("B1", "A1")));
        }
        24 | 241 | 26 | 261 => {
            let mut a = w.to_string();
            let mut c = w.replace(",WA,", ",WC,");
            if matches!(n, 26 | 261) {
                a = a.replace("10:30:00", "10:00:00");
                c = c.replace("09:45:00", "10:00:00");
            }
            let mut rows = [a, wb, c];
            if matches!(n, 241 | 261) {
                rows.reverse()
            }
            files.insert(W1, mk(W1, rows.concat()));
        }
        25 => {
            files.insert(
                L1,
                mk(L1, l.to_owned() + &l.replace(",A,A1,", ",B,A1/team,")),
            );
            files.insert(
                W1,
                mk(
                    W1,
                    w.replace(",WA,", ",team/WA,") + &wb.replace(",B1,WB,", ",A1/team,WA,"),
                ),
            );
        }
        _ => (),
    }
    Ok(files)
}

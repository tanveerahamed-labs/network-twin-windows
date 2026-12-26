//! Capacity arithmetic for Twin 3.3 §§30–31C. No network, clocks or device identifiers.

use crate::{Grade, Study};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

const BP: u128 = 10_000;
const MIB: u128 = 1 << 20;
const GIB: u128 = 1 << 30;
const TIB: u128 = 1 << 40;
const PUBLISH_S: u128 = 900;
const BURST_AGE_S: u128 = 900;
const NS_PER_BP: u128 = 1_000_000_000 / BP;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub fleet: Population,
    pub site: Population,
    pub late: Population,
    pub visit: Visit,
    pub source: Source,
    pub storage: Storage,
    pub supply: Supply,
    pub replay: Replay,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Population {
    pub light: u128,
    pub heavy: u128,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    pub light_s: u128,
    pub heavy_light_units: u128,
    pub light_rows: u128,
    pub heavy_rows: u128,
    pub items_per_device: u128,
    pub other_raw_bytes: u128,
    pub raw_bytes_per_row: u128,
    pub derived_bytes_per_row: u128,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub window_s: u128,
    pub late_s: u128,
    pub utilization_bp: u128,
    pub retry_work_bp: u128,
    pub retry_payload_bp: u128,
    pub wire_overhead_bp: u128,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    pub captures: u128,
    pub copies: u128,
    pub free_bp: u128,
    pub extra_retained_bytes: u128,
}

/// Quotas are supplied ceilings. Missing evidence and zero have different meanings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supply {
    pub fleet_slots: Option<u128>,
    pub account_slots: Option<u128>,
    pub site_slots: Option<u128>,
    pub longest_chain_s: Option<u128>,
    pub uplink_bits_per_s: Option<u128>,
    pub storage_bytes: Option<u128>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    pub single_hold_us: u128,
    pub batch_items: u128,
    pub cycle_ns: u128,
    pub efficiency_bp: u128,
    pub reopen_ms: u128,
    pub drain_ms: u128,
    pub rows_per_s: u128,
    pub validation_ms: u128,
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("heavy-late", "Eight items with a heavy tail"),
        ("four-slot-site", "One site has only four slots"),
        ("r77-six", "Six keep up but miss recovery"),
        ("seven", "Seven fit with less margin"),
        ("cycle-edge", "Exactly on the publication deadline"),
        ("cycle-over", "One extra nanosecond per cycle"),
        ("missing-limits", "Account and uplink unknown"),
        ("light-tail", "Same item count, lighter tail"),
    ]
}

pub fn example(slug: &str) -> Result<Input> {
    let mut input = Input {
        fleet: Population {
            light: 9_800,
            heavy: 200,
        },
        site: Population {
            light: 400,
            heavy: 200,
        },
        late: Population {
            light: 2_300,
            heavy: 200,
        },
        visit: Visit {
            light_s: 60,
            heavy_light_units: 10,
            light_rows: 1_000,
            heavy_rows: 1_000_000,
            items_per_device: 50,
            other_raw_bytes: 2 * MIB,
            raw_bytes_per_row: 150,
            derived_bytes_per_row: 96,
        },
        source: Source {
            window_s: 3_600,
            late_s: 300,
            utilization_bp: 8_000,
            retry_work_bp: 500,
            retry_payload_bp: 0,
            wire_overhead_bp: 0,
        },
        storage: Storage {
            captures: 30,
            copies: 2,
            free_bp: 2_000,
            extra_retained_bytes: 0,
        },
        supply: Supply {
            fleet_slots: Some(263),
            account_slots: Some(263),
            site_slots: Some(54),
            longest_chain_s: Some(600),
            uplink_bits_per_s: Some(1_000_000_000),
            storage_bytes: Some(6 * TIB),
        },
        replay: Replay {
            single_hold_us: 10_000,
            batch_items: 8,
            cycle_ns: 10_000_000,
            efficiency_bp: 8_000,
            reopen_ms: 45_000,
            drain_ms: 1_000,
            rows_per_s: 400_000,
            validation_ms: 90_000,
        },
    };
    match slug {
        "heavy-late" => {}
        "four-slot-site" => input.supply.site_slots = Some(4),
        "r77-six" => input.replay.batch_items = 6,
        "seven" => input.replay.batch_items = 7,
        "cycle-edge" => input.replay.cycle_ns = 12_262_400,
        "cycle-over" => input.replay.cycle_ns = 12_262_401,
        "missing-limits" => {
            input.supply.account_slots = None;
            input.supply.uplink_bits_per_s = None;
        }
        "light-tail" => {
            input.late = Population {
                light: 2_500,
                heavy: 0,
            }
        }
        _ => bail!("Unknown capacity example"),
    }
    Ok(input)
}

impl Population {
    fn count(self) -> u128 {
        self.light + self.heavy
    }

    fn volume(self, v: &Visit) -> Volume {
        let rows = self.light * v.light_rows + self.heavy * v.heavy_rows;
        Volume {
            items: self.count() * v.items_per_device,
            rows,
            raw: self.count() * v.other_raw_bytes + rows * v.raw_bytes_per_row,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Volume {
    items: u128,
    rows: u128,
    raw: u128,
}

// Bound each factor before arithmetic, including direct Rust inputs. Totals are at most
// 10^8 items, 10^12 rows and 1.01 * 10^15 raw bytes. All cross-products use u128.
fn validate(i: &Input) -> Result<()> {
    ensure!(
        i.fleet.light <= 100_000
            && i.fleet.heavy <= 100_000
            && (1..=100_000).contains(&i.fleet.count()),
        "Fleet must contain 1 to 100000 devices"
    );
    for part in [i.site, i.late] {
        ensure!(
            part.light <= i.fleet.light && part.heavy <= i.fleet.heavy && part.count() > 0,
            "Site and late groups must each be nonempty subsets of the fleet by class"
        );
    }
    ensure!(
        i.late.count() < i.fleet.count(),
        "An early group is required"
    );
    let v = &i.visit;
    ensure!(
        (1..=3_600).contains(&v.light_s)
            && (1..=100).contains(&v.heavy_light_units)
            && (1..=10_000_000).contains(&v.light_rows)
            && (v.light_rows..=10_000_000).contains(&v.heavy_rows)
            && (1..=1_000).contains(&v.items_per_device)
            && v.other_raw_bytes <= 100_000_000
            && (1..=1_000).contains(&v.raw_bytes_per_row)
            && (1..=1_000).contains(&v.derived_bytes_per_row),
        "Visit duration, items, rows or bytes outside the capacity profile"
    );
    let s = &i.source;
    ensure!(
        (2..=86_400).contains(&s.window_s)
            && (1..s.window_s).contains(&s.late_s)
            && (1..=BP).contains(&s.utilization_bp)
            && s.retry_work_bp <= BP
            && s.retry_payload_bp <= BP
            && s.wire_overhead_bp <= BP,
        "Check the source window, late interval and basis points"
    );
    let k = &i.storage;
    ensure!(
        (1..=366).contains(&k.captures)
            && (1..=8).contains(&k.copies)
            && k.free_bp < BP
            && k.extra_retained_bytes <= 9_000_000_000_000_000,
        "Check retention, copies, free space and extra storage"
    );
    let q = &i.supply;
    ensure!(
        [q.fleet_slots, q.account_slots, q.site_slots]
            .into_iter()
            .flatten()
            .all(|n| n <= 100_000)
            && q.longest_chain_s.is_none_or(|n| n <= 1_000_000_000)
            && q.uplink_bits_per_s
                .is_none_or(|n| n <= 9_000_000_000_000_000)
            && q.storage_bytes.is_none_or(|n| n <= 9_000_000_000_000_000),
        "Supply value exceeds the capacity profile"
    );
    let r = &i.replay;
    ensure!(
        (1..=1_000_000).contains(&r.single_hold_us)
            && (1..=8).contains(&r.batch_items)
            && (1..=1_000_000_000).contains(&r.cycle_ns)
            && (1..=BP).contains(&r.efficiency_bp)
            && (1..=1_000_000_000).contains(&r.rows_per_s)
            && [r.reopen_ms, r.drain_ms, r.validation_ms]
                .iter()
                .all(|&ms| ms <= 3_600_000),
        "Check replay phase durations, rates and compatible batch size"
    );
    Ok(())
}

// Round only for display. Equality, ceilings and signs are decided on integers.
fn decimal(n: u128, d: u128, places: usize) -> String {
    let scale = 10_u128.pow(places as u32);
    let rounded = (n * scale + d / 2) / d;
    format!("{}.{:0places$}", rounded / scale, rounded % scale)
}

fn elapsed(n: u128, d: u128) -> String {
    if n != 0 && n * 10_000 < d {
        if n * 1_000_000_000_000 < d {
            return format!("{n}/{d} s");
        }
        format!("{} microseconds", decimal(n * 1_000_000, d, 6))
    } else {
        format!("{} s", decimal(n, d, 4))
    }
}

fn passes(ok: bool) -> Grade {
    if ok { Grade::Clear } else { Grade::Block }
}

fn pointers(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| (*s).to_owned()).collect()
}

fn quota(demand: u128, supplied: Option<u128>, unit: &str) -> (Grade, String) {
    match supplied {
        None => (
            Grade::Hold,
            format!("Need {demand} {unit}. The limit is unknown."),
        ),
        Some(n) => (
            passes(demand <= n),
            format!("Need {demand} {unit} against a fixed limit of {n}."),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slots {
    work_s: u128,
    raw: u128,
    pooled: u128,
    whole: Option<u128>,
    units: u128,
}

fn slots(p: Population, i: &Input) -> Slots {
    let v = &i.visit;
    let s = &i.source;
    let units_needed = p.light + p.heavy * v.heavy_light_units;
    let work_s = units_needed * v.light_s;
    let window = s.window_s * s.utilization_bp;
    let reserve = BP + s.retry_work_bp;
    let units = window / (v.light_s * reserve);
    let heavy_places = units / v.heavy_light_units;
    // A heavy visit occupies integral light units. Pack heavy visits first and fill
    // the remaining holes with single units. Both ceilings are therefore necessary.
    let whole = if units == 0 || (p.heavy > 0 && heavy_places == 0) {
        None
    } else {
        Some(
            units_needed
                .div_ceil(units)
                .max(p.heavy.div_ceil(heavy_places.max(1))),
        )
    };
    Slots {
        work_s,
        raw: work_s.div_ceil(s.window_s),
        pooled: (work_s * reserve).div_ceil(window),
        whole,
        units,
    }
}

impl Slots {
    fn label(self) -> String {
        let whole = self
            .whole
            .map_or_else(|| "impossible".into(), |n| n.to_string());
        format!("{} raw / {} pooled / {whole} whole", self.raw, self.pooled)
    }

    fn check(self, p: Population, limit: Option<u128>, i: &Input) -> (Grade, String) {
        let (grade, mut detail) = match self.whole {
            None => (
                Grade::Block,
                "Even one required visit exceeds its per-slot budget.".into(),
            ),
            Some(need) => quota(need, limit, "whole-visit slots"),
        };
        let s = &i.source;
        detail.push_str(&format!(
            " {} session seconds. Each reserved slot fits {} light units.",
            self.work_s, self.units
        ));
        if let Some(n) = limit {
            if n > 0 {
                detail.push_str(&format!(
                    " With {n} slots the pooled minimum is {} min raw or {} min with reserves.",
                    decimal(self.work_s, n * 60, 2),
                    decimal(
                        self.work_s * (BP + s.retry_work_bp),
                        n * 60 * s.utilization_bp,
                        2
                    ),
                ));
            }
            if grade == Grade::Block {
                // Maximize visit count by fitting the cheapest class first.
                let capacity = self.units * n;
                let light = p.light.min(capacity);
                let weight = i.visit.heavy_light_units;
                let heavy = p
                    .heavy
                    .min((capacity - light) / weight)
                    .min(n * (self.units / weight));
                detail.push_str(&format!(
                    " At least {} visits cannot fit. Completeness of route and history answers for that scope is at risk. No device identities were supplied.",
                    p.count() - light - heavy,
                ));
            }
        }
        (grade, detail)
    }
}

fn source_limits(i: &Input, r: &mut Study) {
    let fleet = slots(i.fleet, i);
    let site = slots(i.site, i);
    r.metric("Fleet slots", fleet.label());
    r.metric("Site slots", site.label());
    for (key, title, count, p, limit, path) in [
        (
            "fleet",
            "Fleet concurrency",
            fleet,
            i.fleet,
            i.supply.fleet_slots,
            "/fleet",
        ),
        (
            "account",
            "Shared account limit",
            fleet,
            i.fleet,
            i.supply.account_slots,
            "/fleet",
        ),
        (
            "site",
            "Concentrated site demand",
            site,
            i.site,
            i.supply.site_slots,
            "/site",
        ),
    ] {
        let (grade, detail) = count.check(p, limit, i);
        r.finding(
            key,
            grade,
            title,
            detail,
            pointers(&[path, "/visit", "/source", "/supply"]),
        );
    }
    let (grade, detail) = match i.supply.longest_chain_s {
        Some(seconds) => (
            passes(seconds <= i.source.window_s),
            format!("The supplied prerequisite chain takes {seconds} s within a {} s source budget. Extra slots cannot shorten a serial chain.", i.source.window_s),
        ),
        None => (Grade::Hold, "Longest prerequisite chain unknown. Parallel slot totals cannot establish its duration.".into()),
    };
    r.finding(
        "chain",
        grade,
        "Longest prerequisite chain",
        detail,
        pointers(&["/source/window_s", "/supply"]),
    );
}

fn volumes(i: &Input, r: &mut Study, fleet: Volume, late: Volume) {
    let s = &i.source;
    let v = &i.visit;
    let k = &i.storage;
    let derived = fleet.rows * v.derived_bytes_per_row;
    let retained = k.captures * k.copies;
    let base = (fleet.raw + derived) * retained * BP;
    let retry = fleet.raw * s.retry_payload_bp * retained;
    let usable = BP - k.free_bp;
    let required = (base + retry + k.extra_retained_bytes * BP).div_ceil(usable);
    r.metric(
        "Full capture",
        format!(
            "{} items / {} rows / {} raw bytes",
            fleet.items, fleet.rows, fleet.raw
        ),
    );
    r.metric(
        "Late capture",
        format!(
            "{} items / {} rows / {} raw bytes",
            late.items, late.rows, late.raw
        ),
    );
    r.metric(
        "Heavy share of rows",
        format!(
            "{}%",
            decimal(100 * i.fleet.heavy * v.heavy_rows, fleet.rows, 2)
        ),
    );
    r.metric(
        "Raw per capture",
        format!("{} GiB", decimal(fleet.raw, GIB, 2)),
    );
    r.metric(
        "Three derived generations",
        format!("{} GiB", decimal(3 * derived, GIB, 2)),
    );
    r.metric(
        "Retention with free space",
        format!("{} TiB", decimal(required, TIB, 3)),
    );
    let (grade, detail) = quota(required, i.supply.storage_bytes, "bytes");
    r.finding("storage", grade, "Retained raw and derived data", format!(
        "{detail} {} captures with {} total copies, {} bytes of other retained work and {}% free. Base provision is {} TiB. Retry bytes add {} GiB per capture and {} TiB provisioned. Retry time alone contributes no bytes. Indexes, backups, logs and staging count only if budgeted.",
        k.captures, k.copies, k.extra_retained_bytes, decimal(k.free_bp, 100, 2),
        decimal(base, usable * TIB, 3), decimal(fleet.raw * s.retry_payload_bp, BP * GIB, 2),
        decimal(retry, usable * TIB, 3)
    ), pointers(&["/fleet", "/visit", "/source/retry_payload_bp", "/storage", "/supply"]));

    let wire = 8 * (BP + s.retry_payload_bp) * (BP + s.wire_overhead_bp);
    let demand = |bytes: u128, seconds: u128| (bytes * wire).div_ceil(seconds * BP * BP);
    let full = demand(fleet.raw, s.window_s);
    let early = demand(fleet.raw - late.raw, s.window_s - s.late_s);
    let tail = demand(late.raw, s.late_s);
    let peak = full.max(early).max(tail);
    r.metric(
        "Uplink, full / early / late",
        format!(
            "{} / {} / {} Mbit/s",
            decimal(full, 1_000_000, 2),
            decimal(early, 1_000_000, 2),
            decimal(tail, 1_000_000, 2)
        ),
    );
    let (grade, detail) = quota(peak, i.supply.uplink_bits_per_s, "bit/s");
    r.finding("uplink", grade, "Source link across both intervals", format!(
        "{detail} Full, early and late intervals require {full}, {early} and {tail} bit/s respectively after retry bytes and wire overhead. These are segment averages. A shorter spike can require more. The replay reads saved bytes on a separate clock."
    ), pointers(&["/fleet", "/late", "/visit", "/source", "/supply"]));

    let late_heavy_rows = i.late.heavy * v.heavy_rows;
    r.metric(
        "Late heavy rows alone",
        format!(
            "{} rows/s minimum across {PUBLISH_S} s",
            late_heavy_rows.div_ceil(PUBLISH_S)
        ),
    );
    let light = Population {
        light: i.late.count(),
        heavy: 0,
    }
    .volume(v);
    r.finding("mix", Grade::Clear, "What hides behind equal item counts", format!(
        "Section 31C sensitivity only. {} late light and {} late heavy devices imply {} rows and {} bytes. A hypothetical all-light group of the same size would imply {} rows and {} bytes. That is a {}x row ratio. The calculation groups {} items per device and does not establish their identities.",
        i.late.light, i.late.heavy, late.rows, late.raw, light.rows, light.raw,
        decimal(late.rows, light.rows, 2), v.items_per_device,
    ), pointers(&["/late", "/visit"]));
}

fn arrivals(i: &Input, r: &mut Study, fleet: Volume, late: Volume) {
    let s = &i.source;
    let a = &i.replay;
    let early_s = s.window_s - s.late_s;
    let early_items = fleet.items - late.items;
    let (peak, span) = if late.items * early_s >= early_items * s.late_s {
        (late.items, s.late_s)
    } else {
        (early_items, early_s)
    };
    let per_item = a.efficiency_bp * NS_PER_BP;
    let min_batch = (peak * a.cycle_ns).div_ceil(span * per_item);
    let max_ns = (span * per_item * a.batch_items) / peak;
    r.metric(
        "Offered, full / early / late",
        format!(
            "{} / {} / {} items/s",
            decimal(fleet.items, s.window_s, 2),
            decimal(early_items, early_s, 2),
            decimal(late.items, s.late_s, 2)
        ),
    );
    r.metric(
        "Selected effective pace",
        format!(
            "{} items/s",
            decimal(per_item * a.batch_items, a.cycle_ns, 3)
        ),
    );
    r.finding("arrivals", passes(a.batch_items >= min_batch), "Can the partition keep up?", format!(
        "At {}% efficiency the faster segment needs at least {min_batch} items per cycle. With {} items its cycle ceiling is {max_ns} ns. The chosen cycle takes {} ns. This checks offered rates before interruption.",
        decimal(a.efficiency_bp, 100, 2), a.batch_items, a.cycle_ns,
    ), pointers(&["/fleet", "/late", "/visit/items_per_device", "/source/window_s", "/source/late_s", "/replay"]));

    let hold = a.single_hold_us;
    let backlog = fleet.items.saturating_sub(s.window_s * 1_000_000 / hold);
    let outstanding = late
        .items
        .saturating_sub((s.late_s + PUBLISH_S) * 1_000_000 / hold);
    let last_age = (late.items * hold).saturating_sub(s.late_s * 1_000_000);
    let last_finish = decimal(early_s * 1_000_000 + late.items * hold, 1_000_000, 4);
    r.metric(
        "Single-item backlog at close",
        format!("at least {backlog} items"),
    );
    r.finding("serial-control", Grade::Clear, "Single-item control, outside the selected design", format!(
        "At {hold} microseconds per item on one owner, even continuous service caps at {}/s. At least {backlog} remain at close under the full offer. Late work alone consumes {} s. Starting at the first late arrival leaves at least {outstanding} outstanding at publication. The final late item cannot finish before {last_finish} s from the start. Its age is at least {} s. This comparison assumes no extra waiting and no efficiency deduction.",
        decimal(1_000_000, hold, 3), decimal(late.items * hold, 1_000_000, 4), decimal(last_age, 1_000_000, 4),
    ), pointers(&["/fleet", "/late", "/visit/items_per_device", "/source/window_s", "/source/late_s", "/replay/single_hold_us"]));
}

// All serial terms share this exact time base. A fill of b multiplies the
// denominator by b, so acceptance remains a rate calculation even for 125000 / 7.
// The separate drain estimate pays for the final partial flush.
#[derive(Clone, Copy)]
struct Budget {
    late_items: u128,
    cycle_ticks: u128,
    drain_ticks: u128,
    ticks_per_s: u128,
    fixed: u128,
    accept_one: u128,
    available: u128,
}

impl Budget {
    fn new(a: &Replay, fleet: Volume, late: Volume) -> Self {
        let ticks_per_s = a.rows_per_s * a.efficiency_bp * NS_PER_BP;
        let fixed = (a.reopen_ms + a.drain_ms + a.validation_ms) * (ticks_per_s / 1_000)
            + fleet.rows * (ticks_per_s / a.rows_per_s);
        Self {
            late_items: late.items,
            cycle_ticks: a.cycle_ns * a.rows_per_s,
            drain_ticks: a.drain_ms * (ticks_per_s / 1_000),
            ticks_per_s,
            fixed,
            accept_one: late.items * a.cycle_ns * a.rows_per_s,
            available: (PUBLISH_S * ticks_per_s).saturating_sub(fixed),
        }
    }

    fn outcome(self, fill: u128) -> Outcome {
        let d = self.ticks_per_s * fill;
        let mean = self.fixed * fill + self.accept_one;
        // Apply the same whole-cycle correction to every selected or
        // comparison value, including the margin and its chart marker.
        let spare_slots = self.late_items.div_ceil(fill) * fill - self.late_items;
        let extra = (spare_slots * self.cycle_ticks).saturating_sub(self.drain_ticks * fill);
        let n = mean + extra;
        let limit = PUBLISH_S * d;
        let grade = if mean <= limit && n > limit {
            Grade::Hold
        } else {
            passes(n <= limit)
        };
        let delta = elapsed(n.abs_diff(limit), d);
        let margin = if n > limit {
            format!("overrun {delta}")
        } else {
            format!("spare {delta}")
        };
        Outcome {
            extra,
            n,
            d,
            grade,
            margin,
        }
    }
}

struct Outcome {
    extra: u128,
    n: u128,
    d: u128,
    grade: Grade,
    margin: String,
}

fn recovery(i: &Input, r: &mut Study, fleet: Volume, late: Volume) -> Result<()> {
    let a = &i.replay;
    let b = Budget::new(a, fleet, late);
    let chosen = b.outcome(a.batch_items);
    let d = chosen.d;
    let accept = elapsed(b.accept_one, d);
    let rows = elapsed(fleet.rows, a.rows_per_s);
    let total = elapsed(chosen.n, d);
    let budget = elapsed(b.available, b.ticks_per_s);
    let read_rate = decimal(
        late.raw * a.batch_items * a.efficiency_bp * NS_PER_BP,
        MIB * late.items * a.cycle_ns,
        2,
    );
    // The rate estimate may price only a fraction of the last cycle.
    // Count the declared drain toward that fraction once, never twice.
    let extra = chosen.extra;
    let tail = if extra > 0 {
        format!(
            " Add {} to finish the partial cycle after the drain.",
            elapsed(extra, d)
        )
    } else {
        String::new()
    };
    let age_ticks =
        i.source.late_s * d + (a.reopen_ms + a.drain_ms) * (d / 1_000) + b.accept_one + extra;
    let age = elapsed(age_ticks, d);
    let paths = ["/fleet", "/late", "/visit", "/replay"];
    r.metric("Selected publication time", &total);
    r.metric("Publication budget", &chosen.margin);
    r.metric("Time left for acceptance", &budget);
    r.metric("Late saved data read pace", format!("{read_rate} MiB/s"));
    r.metric("Burst age upper bound", &age);
    let floor = if b.available > 0 {
        let rate = decimal(late.items * b.ticks_per_s, b.available, 3);
        let fill = decimal(b.accept_one, b.available, 5);
        let whole = b.accept_one.div_ceil(b.available);
        let mean_ns = (b.available * a.batch_items) / (late.items * a.rows_per_s);
        let cycles = late.items.div_ceil(a.batch_items);
        let whole_ns = (b.available + b.drain_ticks) / (cycles * a.rows_per_s);
        let ns = mean_ns.min(whole_ns);
        format!(
            "Recovery needs about {rate} items/s and mean fill {fill}, or at least {whole} whole items per cycle. With up to {} items, the mean-rate ceiling is {mean_ns} ns. Allowing {cycles} complete cycles and the declared drain, the cycle ceiling is {ns} ns.",
            a.batch_items
        )
    } else {
        "Other phases consume the publication budget. No positive acceptance interval remains."
            .to_owned()
    };
    r.finding("recovery", chosen.grade, "Serial publication budget", format!(
        "After the cut, allow {} ms to reopen, {accept} for {} late items, {} ms to drain, {rows} to process all {} rows, and {} ms for validation.{tail} Total {total} against {PUBLISH_S} s, {}. Only {budget} is available for acceptance. {floor} It requires reading {} late bytes at about {read_rate} MiB/s during acceptance. The cycle includes reads, waits, conflicts, commit and independent coverage. Count unique covered items only.",
        a.reopen_ms, late.items, a.drain_ms, fleet.rows, a.validation_ms, chosen.margin, late.raw,
    ), pointers(&paths));
    if extra > 0 {
        let mean = elapsed(chosen.n - extra, d);
        r.metric("Mean time before final-cycle adjustment", &mean);
        r.finding("tail-cycle",chosen.grade,"A partial batch still takes a full cycle",format!(
            "The unadjusted mean is {mean}. After using the declared drain once, allow at least {} more. The whole-cycle floor is {total} against {PUBLISH_S} s. Test exact batch compatibility in replay.",
            elapsed(extra,d)), pointers(&paths));
    }
    r.finding(
        "reopen",
        passes(a.reopen_ms <= 45_000),
        "Reopening has its own deadline",
        format!(
            "{} ms allowed in the model against the hard 45000 ms limit.",
            a.reopen_ms
        ),
        pointers(&["/replay/reopen_ms"]),
    );
    r.finding(
        "validation",
        passes(a.validation_ms <= 90_000),
        "Validation has its own deadline",
        format!(
            "{} ms allowed in the model against the hard 90000 ms limit.",
            a.validation_ms
        ),
        pointers(&["/replay/validation_ms"]),
    );
    let age_grade = if age_ticks <= BURST_AGE_S * d {
        Grade::Clear
    } else {
        Grade::Hold
    };
    r.summary = format!(
        "{} devices with {} items each. At the cut, {} late items remain. With {} per batch the publication estimate is {total} against {PUBLISH_S} s ({}). The separate age bound is {age} against {BURST_AGE_S} s ({}). The overall result includes source and phase limits.",
        i.fleet.count(),
        i.visit.items_per_device,
        late.items,
        a.batch_items,
        chosen.grade.label(),
        age_grade.label()
    );
    r.finding("burst-age", age_grade, "Can the burst age be bounded?",
        format!("Charging the entire {} s segment, reopening, acceptance and drain gives a conservative upper bound of {age} against {BURST_AGE_S} s. A loose bound leaves this check open. Individual scheduled ages need a replay trace.", i.source.late_s),
        pointers(&["/late", "/visit/items_per_device", "/source/late_s", "/replay"]));

    // Alternative bars never vote on the selected case. The chart rounds UP to milliseconds.
    let mut cases = Vec::new();
    for fill in 1..=8 {
        if fill < 6 && fill != a.batch_items {
            continue;
        }
        let case = b.outcome(fill);
        let label = if fill == a.batch_items {
            "selected"
        } else {
            "comparison"
        };
        r.point(
            format!("{fill} items, {label} (ms)"),
            u64::try_from((case.n * 1_000).div_ceil(case.d))?,
            u64::try_from(PUBLISH_S * 1_000)?,
            case.grade,
        );
        let pace = decimal(fill * a.efficiency_bp * NS_PER_BP, a.cycle_ns, 3);
        cases.push(format!(
            "{fill} items at {pace}/s take {}, {}.",
            elapsed(case.n, case.d),
            case.margin
        ));
    }
    r.finding("sensitivity", Grade::Clear, "Batch sensitivity under the same assumptions", format!(
        "{} Only the selected batch determines the recovery result. The chart rounds up to whole milliseconds. Each rate estimate charges the uncovered part of its final cycle once. No actual flush timing or batch compatibility has been verified.",
        cases.join(" "),
    ), pointers(&paths));
    Ok(())
}

pub fn evaluate(input: &Input) -> Result<Study> {
    validate(input)?;
    let fleet = input.fleet.volume(&input.visit);
    let late = input.late.volume(&input.visit);
    let mut report = Study::new(
        "capacity",
        "Do collection and publication fit their windows?",
        format!("Planning model for {} devices.", input.fleet.count()),
        "Compare the selected batch with the six-item sensitivity. Verify individual ages, actual cycle costs and scheduled work separately.",
    );
    source_limits(input, &mut report);
    volumes(input, &mut report, fleet, late);
    let source_grade = report.grade;
    arrivals(input, &mut report, fleet, late);
    recovery(input, &mut report, fleet, late)?;
    report.metrics.sort_by_key(|m| match m.label.as_str() {
        "Selected publication time" => 0,
        "Burst age upper bound" => 1,
        _ => 2,
    });
    report.next = match (source_grade, report.grade) {
        (Grade::Block, _) => "Replan the affected source scope or window before relying on its answers. Keep each fixed safety limit. The replay assumes every item is already saved.".into(),
        (_, Grade::Block) => "Check the missed replay constraint first. Compare the same work at six, seven and eight compatible items, keeping the hard phase deadlines fixed.".into(),
        (Grade::Hold, _) => "Supply each missing source limit or chain duration. Preserve unknowns where evidence is unavailable.".into(),
        (_, Grade::Hold) if report.findings.iter().any(|f|f.id=="tail-cycle" && f.grade==Grade::Hold) => "Include the complete final cycle. Verify the drain and each item age in replay before relying on the estimate.".into(),
        (_, Grade::Hold) => "Check each original offer and covered acceptance time. A passing publication estimate cannot establish the age of every item.".into(),
        _ => report.next,
    };
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn standard() -> Input {
        example("heavy-late").unwrap()
    }

    fn detail<'a>(report: &'a Study, id: &str) -> &'a str {
        &report.findings.iter().find(|f| f.id == id).unwrap().detail
    }

    fn grade(report: &Study, id: &str) -> Grade {
        report.findings.iter().find(|f| f.id == id).unwrap().grade
    }

    fn metric<'a>(report: &'a Study, label: &str) -> &'a str {
        &report
            .metrics
            .iter()
            .find(|m| m.label == label)
            .unwrap()
            .value
    }

    #[test]
    fn examples_round_trip_and_every_witness_resolves() {
        for &(slug, _) in examples() {
            let encoded = serde_json::to_value(example(slug).unwrap()).unwrap();
            let i: Input = serde_json::from_value(encoded.clone()).unwrap();
            let report = evaluate(&i).unwrap();
            let expected = match slug {
                "missing-limits" => Grade::Hold,
                "four-slot-site" | "cycle-over" | "r77-six" => Grade::Block,
                _ => Grade::Clear,
            };
            assert!(report.grade == expected, "{slug}");
            let mut ids = BTreeSet::new();
            for f in &report.findings {
                assert!(ids.insert(&f.id));
                assert!(!f.witnesses.is_empty());
                let mut paths = BTreeSet::new();
                for path in &f.witnesses {
                    assert!(paths.insert(path) && encoded.pointer(path).is_some());
                }
            }
        }
    }

    #[test]
    fn a_small_tail_never_earns_a_clear_from_a_fraction_of_one_cycle() {
        let mut request = standard();
        request.late = Population { light: 1, heavy: 0 };
        request.visit.items_per_device = 1;
        request.replay.cycle_ns = 1_000_000_000;
        request.replay.efficiency_bp = 10_000;
        request.replay.rows_per_s = 274_428;
        request.replay.drain_ms = 0;
        let partial = evaluate(&request).unwrap();
        assert_eq!(partial.grade, Grade::Hold);
        assert_eq!(metric(&partial, "Selected publication time"), "900.4992 s");
        assert_eq!(metric(&partial, "Publication budget"), "overrun 0.4992 s");
        assert_eq!(
            metric(&partial, "Mean time before final-cycle adjustment"),
            "899.6242 s"
        );
        assert_eq!(grade(&partial, "recovery"), Grade::Hold);
        assert!(detail(&partial, "recovery").contains("cycle ceiling is 500750652 ns"));
        assert!(partial.summary.contains("900.4992 s against 900 s (Hold)"));
        let shown = partial
            .points
            .iter()
            .find(|p| p.label.contains("selected"))
            .unwrap();
        assert_eq!((shown.value, shown.grade), (900500, Grade::Hold));
        assert!(
            partial
                .findings
                .iter()
                .any(|f| f.id == "tail-cycle" && f.grade == Grade::Hold)
        );
        request.replay.rows_per_s = 400_000;
        request.replay.drain_ms = 875;
        let enough = evaluate(&request).unwrap();
        assert_eq!(enough.grade, Grade::Clear);
        assert!(!enough.findings.iter().any(|f| f.id == "tail-cycle"));
        request.replay.drain_ms = 0;
        request.late.light = 8;
        let whole = evaluate(&request).unwrap();
        assert_eq!(whole.grade, Grade::Clear);
        assert!(!whole.findings.iter().any(|f| f.id == "tail-cycle"));
    }
    #[test]
    fn section_30_slot_tiers_and_site_concentration() {
        let i = standard();
        for (count, raw, pooled, whole) in [
            (100, 2, 3, 3),
            (1_000, 20, 26, 27),
            (10_000, 197, 259, 263),
            (100_000, 1_967, 2_582, 2_623),
        ] {
            let p = Population {
                light: count * 98 / 100,
                heavy: count * 2 / 100,
            };
            let actual = slots(p, &i);
            assert_eq!(
                (actual.raw, actual.pooled, actual.whole),
                (raw, pooled, Some(whole))
            );
        }
        assert_eq!(slots(i.fleet, &i).work_s, 708_000);
        let report = evaluate(&example("four-slot-site").unwrap()).unwrap();
        assert_eq!(
            metric(&report, "Site slots"),
            "40 raw / 53 pooled / 54 whole"
        );
        assert!(grade(&report, "fleet") == Grade::Clear);
        assert!(grade(&report, "site") == Grade::Block);
        assert!(grade(&report, "recovery") == Grade::Clear);
        for expected in [
            "144000 session seconds",
            "600.00 min",
            "787.50 min",
            "420 visits",
        ] {
            assert!(detail(&report, "site").contains(expected));
        }
    }

    // Enumerate the heavy placements one bin at a time, independently of the ceilings.
    fn fit(slots_left: u128, units: u128, weight: u128, p: Population) -> bool {
        if slots_left == 0 {
            return p.count() == 0;
        }
        (0..=p.heavy.min(units / weight)).any(|h| {
            let rest = Population {
                heavy: p.heavy - h,
                light: p.light.saturating_sub(units - h * weight),
            };
            fit(slots_left - 1, units, weight, rest)
        })
    }

    #[test]
    fn whole_visit_formula_agrees_with_small_enumerations() {
        let mut i = standard();
        i.source.retry_work_bp = 0;
        i.source.utilization_bp = BP;
        for units in 1..=6 {
            i.source.window_s = units * i.visit.light_s;
            i.source.late_s = 1;
            for weight in 1..=5 {
                i.visit.heavy_light_units = weight;
                for light in 0..=4 {
                    for heavy in 0..=3 {
                        let p = Population { light, heavy };
                        let expected = (0..=p.count()).find(|&n| fit(n, units, weight, p));
                        assert_eq!(slots(p, &i).whole, expected);
                    }
                }
            }
        }
    }

    #[test]
    fn limits_do_not_create_supply_or_mask_missing_evidence() {
        let mut i = example("missing-limits").unwrap();
        i.supply.site_slots = Some(0);
        i.supply.longest_chain_s = None;
        let result = evaluate(&i).unwrap();
        assert!(result.grade == Grade::Block);
        assert!(grade(&result, "account") == Grade::Hold);
        assert!(grade(&result, "uplink") == Grade::Hold);
        assert!(grade(&result, "chain") == Grade::Hold);
        assert!(grade(&result, "site") == Grade::Block);
        assert!(detail(&result, "site").contains("600 visits"));
        i.source.window_s = 301;
        i.supply.site_slots = None;
        let impossible = evaluate(&i).unwrap();
        assert!(grade(&impossible, "site") == Grade::Block);
        assert!(detail(&impossible, "site").contains("exceeds its per-slot budget"));
    }

    #[test]
    fn equality_is_allowed_at_each_fixed_quota() {
        for d in [0_u128, 1, 2] {
            let mut i = standard();
            i.supply.fleet_slots = Some(262 + d);
            i.supply.account_slots = Some(262 + d);
            i.supply.site_slots = Some(53 + d);
            i.supply.longest_chain_s = Some(3_601 - d);
            i.supply.uplink_bits_per_s = Some(949_010_133 + d);
            i.supply.storage_bytes = Some(5_443_673_999_999 + d);
            let report = evaluate(&i).unwrap();
            for name in ["fleet", "account", "site", "chain", "uplink", "storage"] {
                assert!(grade(&report, name) == passes(d >= 1), "{name}");
            }
        }
    }

    #[test]
    fn heavy_and_light_tails_have_equal_items_but_different_costs() {
        let i = standard();
        let fleet = i.fleet.volume(&i.visit);
        assert_eq!(
            (fleet.items, fleet.rows, fleet.raw),
            (500_000, 209_800_000, 52_441_520_000)
        );
        let late = i.late.volume(&i.visit);
        assert_eq!(
            (late.items, late.rows, late.raw),
            (125_000, 202_300_000, 35_587_880_000)
        );
        let light = example("light-tail").unwrap().late.volume(&i.visit);
        assert_eq!(
            (light.items, light.rows, light.raw),
            (125_000, 2_500_000, 5_617_880_000)
        );
        let report = evaluate(&i).unwrap();
        assert!(detail(&report, "mix").contains("80.92x"));
        assert_eq!(
            metric(&report, "Late heavy rows alone"),
            "222223 rows/s minimum across 900 s"
        );
        assert_eq!(metric(&report, "Heavy share of rows"), "95.33%");
        assert_eq!(metric(&report, "Three derived generations"), "56.27 GiB");
        assert_eq!(metric(&report, "Raw per capture"), "48.84 GiB");
        assert_eq!(metric(&report, "Retention with free space"), "4.951 TiB");
        assert_eq!(metric(&report, "Late saved data read pace"), "173.77 MiB/s");
        assert_eq!(
            metric(&report, "Uplink, full / early / late"),
            "116.54 / 40.86 / 949.01 Mbit/s"
        );
    }

    #[test]
    fn retries_are_separate_and_early_transfer_can_bind() {
        let mut i = standard();
        i.source.retry_work_bp = 2_000;
        let time_only = evaluate(&i).unwrap();
        assert_eq!(metric(&time_only, "Retention with free space"), "4.951 TiB");
        assert!(grade(&time_only, "uplink") == Grade::Clear);
        i.source.retry_payload_bp = 500;
        i.source.wire_overhead_bp = 100;
        let additional = evaluate(&i).unwrap();
        assert!(detail(&additional, "storage").contains("2.44 GiB per capture and 0.179 TiB"));
        assert!(grade(&additional, "uplink") == Grade::Block);
        i = example("light-tail").unwrap();
        i.source.late_s = 3_300;
        i.supply.uplink_bits_per_s = Some(120_000_000);
        let early = evaluate(&i).unwrap();
        assert!(grade(&early, "uplink") == Grade::Block);
        assert!(detail(&early, "uplink").contains("1248630400"));
    }

    #[test]
    fn six_sustains_arrivals_but_fails_recovery_r77() {
        let report = evaluate(&example("r77-six").unwrap()).unwrap();
        assert_eq!(
            metric(&report, "Selected effective pace"),
            "480.000 items/s"
        );
        assert!(grade(&report, "arrivals") == Grade::Clear);
        assert!(grade(&report, "recovery") == Grade::Block);
        assert_eq!(metric(&report, "Publication budget"), "overrun 20.9167 s");
        assert_eq!(metric(&report, "Selected publication time"), "920.9167 s");
        assert!(detail(&report, "sensitivity").contains("883.7143 s, spare 16.2857 s"));
        assert!(detail(&report, "sensitivity").contains("855.8125 s, spare 44.1875 s"));
        assert!(detail(&report, "serial-control").contains("140000 remain"));
        assert!(detail(&report, "serial-control").contains("5000 outstanding"));
        assert!(detail(&report, "serial-control").contains("950.0000 s"));
        assert!(detail(&report, "serial-control").contains("4550.0000 s"));
    }

    #[test]
    fn cycle_thresholds_are_inclusive_and_unrounded() {
        let mut i = standard();
        let baseline = evaluate(&i).unwrap();
        assert_eq!(metric(&baseline, "Burst age upper bound"), "541.3125 s");
        assert_eq!(metric(&baseline, "Time left for acceptance"), "239.5000 s");
        for expected in ["521.921 items/s", "6.52401", "12262400 ns"] {
            assert!(detail(&baseline, "recovery").contains(expected));
        }
        assert!(detail(&baseline, "arrivals").contains("15360000 ns"));
        for (id, edge) in [("recovery", 12_262_400), ("arrivals", 15_360_000)] {
            for ns in [edge - 1, edge, edge + 1] {
                i.replay.cycle_ns = ns;
                let report = evaluate(&i).unwrap();
                assert!(grade(&report, id) == passes(ns <= edge));
                if id == "recovery" && ns > edge {
                    assert_eq!(
                        metric(&report, "Publication budget"),
                        "overrun 19.531250 microseconds"
                    );
                }
            }
        }
    }

    #[test]
    fn a_corrected_partial_cycle_has_its_own_inclusive_age_boundary() {
        let mut s = standard();
        s.late = Population { light: 1, heavy: 0 };
        s.visit.items_per_device = 1;
        s.replay.cycle_ns = 1_000_000_000;
        s.replay.efficiency_bp = 5_000;
        s.replay.drain_ms = 0;
        for (segment, expected) in [(853, Grade::Clear), (854, Grade::Hold)] {
            s.source.late_s = segment;
            let r = evaluate(&s).unwrap();
            assert_eq!(
                metric(&r, "Burst age upper bound"),
                format!("{}.0000 s", segment + 47)
            );
            assert_eq!(grade(&r, "recovery"), Grade::Clear);
            assert_eq!(grade(&r, "burst-age"), expected);
        }
        for (reopen, validate) in [(45_001, 90_000), (45_000, 90_001)] {
            let mut x = standard();
            x.replay.reopen_ms = reopen;
            x.replay.validation_ms = validate;
            let r = evaluate(&x).unwrap();
            assert_eq!(grade(&r, "reopen"), passes(reopen <= 45_000));
            assert_eq!(grade(&r, "validation"), passes(validate <= 90_000));
            assert_eq!(r.grade, Grade::Block);
        }
    }

    #[test]
    fn phase_limits_are_independent_and_no_time_is_a_block() {
        let mut i = standard();
        i.replay.reopen_ms += 1;
        i.replay.validation_ms += 1;
        let report = evaluate(&i).unwrap();
        assert!(grade(&report, "recovery") == Grade::Clear);
        assert!(grade(&report, "reopen") == Grade::Block);
        assert!(grade(&report, "validation") == Grade::Block);
        i = standard();
        i.replay.drain_ms = 240_500;
        let no_time = evaluate(&i).unwrap();
        assert_eq!(metric(&no_time, "Time left for acceptance"), "0.0000 s");
        assert!(grade(&no_time, "recovery") == Grade::Block);
        i = standard();
        i.source.late_s = 700;
        let loose = evaluate(&i).unwrap();
        assert!(grade(&loose, "burst-age") == Grade::Hold);
        assert!(grade(&loose, "recovery") == Grade::Clear);
    }

    #[test]
    fn a_publication_at_the_deadline_cannot_grant_the_separate_item_age_check() {
        let mut i = standard();
        i.fleet.light = 5000;
        i.site = Population {
            light: 320,
            heavy: 60,
        };
        i.late = Population {
            light: 2250,
            heavy: 150,
        };
        i.visit.heavy_rows = 500_000;
        i.replay.batch_items = 4;
        i.replay.efficiency_bp = 7500;
        i.replay.cycle_ns = 8_750_000;
        i.replay.rows_per_s = 250_000;
        for (segment, validation, publication, age, overall) in [
            (504, 84_000, Grade::Clear, Grade::Clear, Grade::Clear),
            (505, 84_000, Grade::Clear, Grade::Hold, Grade::Hold),
            (600, 84_000, Grade::Clear, Grade::Hold, Grade::Hold),
            (504, 84_001, Grade::Block, Grade::Clear, Grade::Block),
        ] {
            i.source.late_s = segment;
            i.replay.validation_ms = validation;
            let study = evaluate(&i).unwrap();
            assert_eq!(
                (
                    grade(&study, "recovery"),
                    grade(&study, "burst-age"),
                    study.grade
                ),
                (publication, age, overall)
            );
            assert_eq!(study.metrics[0].label, "Selected publication time");
            assert_eq!(study.metrics[1].label, "Burst age upper bound");
            if segment == 600 {
                assert!(study.summary.contains("900.0000 s against 900 s (Clear)"));
                assert!(study.summary.contains("996.0000 s against 900 s (Hold)"));
            }
        }
    }
    #[test]
    fn invalid_shapes_ranges_and_hostile_integers_fail_before_arithmetic() {
        assert!(example("unknown").is_err());
        let mut value = serde_json::to_value(standard()).unwrap();
        value["visit"]["unexpected"] = true.into();
        assert!(serde_json::from_value::<Input>(value).is_err());
        let mut i = standard();
        i.fleet.heavy = u128::MAX;
        assert!(evaluate(&i).is_err());
        i = standard();
        i.site.light = u128::MAX;
        assert!(evaluate(&i).is_err());
        i = standard();
        i.late.heavy += 1;
        assert!(evaluate(&i).is_err());
        i = standard();
        i.replay.efficiency_bp = 0;
        assert!(evaluate(&i).is_err());
        i = standard();
        i.storage.free_bp = BP;
        assert!(evaluate(&i).is_err());
        i = standard();
        i.source.late_s = i.source.window_s;
        assert!(evaluate(&i).is_err());
        i = standard();
        i.replay.batch_items = 9;
        assert!(evaluate(&i).is_err());
    }

    #[test]
    fn largest_profile_and_slowest_rates_remain_bounded() {
        let mut i = standard();
        i.fleet = Population {
            light: 0,
            heavy: 100_000,
        };
        i.site = i.fleet;
        i.late = Population {
            light: 0,
            heavy: 99_999,
        };
        i.visit.heavy_rows = 10_000_000;
        i.visit.other_raw_bytes = 100_000_000;
        i.visit.raw_bytes_per_row = 1_000;
        i.visit.derived_bytes_per_row = 1_000;
        i.visit.items_per_device = 1_000;
        i.storage.free_bp = 9_999;
        i.storage.copies = 8;
        i.storage.captures = 366;
        i.replay.rows_per_s = 1;
        i.replay.efficiency_bp = 1;
        i.replay.cycle_ns = 1_000_000_000;
        i.replay.batch_items = 1;
        let report = evaluate(&i).unwrap();
        assert!(report.grade == Grade::Block);
        assert!(report.metrics.iter().all(|m| m.value.len() <= 250));
        assert_eq!(report.points.len(), 4);
    }
}

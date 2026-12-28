//! Logic's saved float block (the AuCU's GAMETSPP floats, index 0 = GAMETSPP+16) beside a
//! stand-in whose parameter ids are its own: each tied float (verified on the Mac, plugins/maps-R9)
//! goes to the Studio parameter that does the same job, through the unit's conversion, and comes
//! back the same way. A save starts from the block as Logic saved it: the floats Studio has no
//! control for stay as they were, and a tied float whose Studio value wasn't changed since the
//! load is written back bit for bit (a conversion never rounds an untouched value).

/// How a Logic float and the Studio value relate.
#[derive(Clone, Copy, Debug)]
pub enum Conv {
    /// The same number.
    Same,
    /// studio = logic × mul + add.
    Lin(f64, f64),
    /// A menu or switch: Studio's index i is Logic's value `table[i]`.
    Table(&'static [f32]),
    /// A switch the other way round (Logic 1 = Studio 0).
    Not,
    /// A 0…1 control on an exponential curve: Logic's value = lo × (hi / lo)^studio (times,
    /// rates).
    Exp(f64, f64),
    /// Logic's decibels, Studio's gain factor.
    Db,
    /// A 0…1 control on a square curve: Logic's value = k × studio².
    Sq(f64),
    /// Any pair: (Logic -> Studio, Studio -> Logic).
    Fn(fn(f64) -> f64, fn(f64) -> f64),
}

impl Conv {
    pub fn to_studio(self, x: f32) -> f32 {
        let d = x as f64;
        match self {
            Conv::Same => x,
            Conv::Lin(m, a) => (d * m + a) as f32,
            Conv::Table(t) => t.iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0.0, |(i, _)| i as f32),
            Conv::Not => {
                if x >= 0.5 {
                    0.0
                } else {
                    1.0
                }
            }
            Conv::Exp(lo, hi) => {
                if d <= 0.0 {
                    0.0
                } else {
                    ((d / lo).ln() / (hi / lo).ln()) as f32
                }
            }
            Conv::Db => 10f64.powf(d / 20.0) as f32,
            Conv::Sq(k) => (d.max(0.0) / k).sqrt() as f32,
            Conv::Fn(f, _) => f(d) as f32,
        }
    }

    pub fn to_logic(self, v: f32) -> f32 {
        let d = v as f64;
        let y = match self {
            Conv::Same => return v,
            Conv::Lin(m, a) => (d - a) / m,
            Conv::Table(t) => return t.get((v.round().max(0.0) as usize).min(t.len().saturating_sub(1))).copied().unwrap_or(0.0),
            Conv::Not => return if v >= 0.5 { 0.0 } else { 1.0 },
            Conv::Exp(lo, hi) => lo * (hi / lo).powf(d),
            Conv::Db => {
                if d <= 0.0 {
                    -200.0
                } else {
                    20.0 * d.log10()
                }
            }
            Conv::Sq(k) => k * d * d,
            Conv::Fn(_, g) => g(d),
        };
        // (the shortest decimal whose Studio value is this one: Logic's own values are short
        // decimals, and a curve's float can't tell the last digits apart)
        for digits in 1..=9 {
            let r = round_sig(y, digits) as f32;
            if self.to_studio(r).to_bits() == v.to_bits() {
                return r;
            }
        }
        let r = y as f32;
        for c in [f32::from_bits(r.to_bits().wrapping_sub(1)), f32::from_bits(r.to_bits().wrapping_add(1))] {
            if self.to_studio(c).to_bits() == v.to_bits() {
                return c;
            }
        }
        r
    }
}

fn round_sig(x: f64, digits: i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let e = digits - 1 - x.abs().log10().floor() as i32;
    let m = 10f64.powi(e);
    (x * m).round() / m
}

/// One tied float: Logic's index, the Studio parameter, the conversion.
#[derive(Clone, Copy, Debug)]
pub struct Tie {
    pub at: usize,
    pub id: u32,
    pub conv: Conv,
}

pub const fn tie(at: usize, id: u32, conv: Conv) -> Tie {
    Tie { at, id, conv }
}

/// The same float and value.
pub const fn same(at: usize, id: u32) -> Tie {
    Tie { at, id, conv: Conv::Same }
}

/// A loaded block and the Studio value each tie had once loaded.
#[derive(Clone, Debug, Default)]
pub struct LogicBlock {
    block: Vec<f32>,
    seen: Vec<Option<u32>>,
}

impl LogicBlock {
    /// Sets the Studio parameters from Logic's block (`set`), then notes what they read back as
    /// (`get`).
    pub fn load(&mut self, ties: &[Tie], floats: &[f32], mut set: impl FnMut(u32, f32), get: impl Fn(u32) -> f32) {
        self.block = floats.to_vec();
        for t in ties {
            if let Some(&x) = floats.get(t.at) {
                set(t.id, t.conv.to_studio(x));
            }
        }
        self.seen = ties.iter().map(|t| floats.get(t.at).map(|_| get(t.id).to_bits())).collect();
    }

    /// Logic's block for the Studio values now: `base` (the slot's block as read; the loaded one
    /// when empty) with each tie whose value changed since the load written through its
    /// conversion. None while there is no Logic block to write into.
    pub fn save(&self, ties: &[Tie], base: &[f32], get: impl Fn(u32) -> f32) -> Option<Vec<f32>> {
        let mut out = if base.is_empty() { self.block.clone() } else { base.to_vec() };
        if out.is_empty() {
            return None;
        }
        for (k, t) in ties.iter().enumerate() {
            let v = get(t.id);
            if t.at >= out.len() || self.seen.get(k).copied().flatten() == Some(v.to_bits()) {
                continue;
            }
            out[t.at] = t.conv.to_logic(v);
        }
        Some(out)
    }
}

/// `load_floats` and `logic_floats` for a unit with a `LogicBlock` field: `$ties` is a function
/// of the unit giving its table (`|_: &Self| TABLE`, or by model).
#[macro_export]
macro_rules! logic_block_methods {
    ($ties:expr, $field:ident) => {
        fn load_floats(&mut self, floats: &[f32]) {
            let ties: &'static [$crate::logicmap::Tie] = ($ties)(&*self);
            let mut lb = std::mem::take(&mut self.$field);
            {
                let me = std::cell::RefCell::new(&mut *self);
                lb.load(ties, floats, |id, v| $crate::Plugin::set(&mut **me.borrow_mut(), id, v), |id| $crate::Plugin::get(&**me.borrow(), id));
            }
            self.$field = lb;
        }
        fn logic_floats(&self, base: &[f32]) -> Option<Vec<f32>> {
            let ties: &'static [$crate::logicmap::Tie] = ($ties)(self);
            self.$field.save(ties, base, |id| $crate::Plugin::get(self, id))
        }
    };
}

/// Studio values for a unit whose own values are a plain vector (MIDI FX): `values` with the
/// ties set from Logic's block.
pub fn values_from(ties: &[Tie], floats: &[f32], values: &mut [f32]) {
    for t in ties {
        if let (Some(&x), Some(v)) = (floats.get(t.at), values.get_mut(t.id as usize)) {
            *v = t.conv.to_studio(x);
        }
    }
}

/// Logic's block for a plain value vector: `base` with each tie whose value differs from what
/// `base` gives written through its conversion.
pub fn floats_from(ties: &[Tie], values: &[f32], base: &[f32]) -> Vec<f32> {
    let mut out = base.to_vec();
    for t in ties {
        let (Some(&v), Some(&b)) = (values.get(t.id as usize), base.get(t.at)) else { continue };
        if t.conv.to_studio(b).to_bits() != v.to_bits() {
            out[t.at] = t.conv.to_logic(v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_conversions_come_back_bit_for_bit() {
        // (an offset loses a small value's last digits: Lin(0.01, -0.5) can't tell 0.00912078
        // from its neighbours, Studio's float near -0.5 being coarser)
        let common: &[f32] = &[0.6, 37.7953, 15.0794, 100.0, 64.0, 645.0, 1150.0, 2.44];
        for (c, xs) in [(Conv::Lin(0.01, 0.0), common), (Conv::Lin(1.0 / 127.0, 0.0), common), (Conv::Lin(0.01, -0.5), common), (Conv::Exp(1.0, 10000.0), common), (Conv::Sq(1000.0), common), (Conv::Db, &[-84.0, -64.0, 0.0, 2.0, 6.5][..])] {
            for &x in xs {
                assert_eq!(c.to_logic(c.to_studio(x)).to_bits(), x.to_bits(), "{c:?} {x}");
            }
        }
    }
}

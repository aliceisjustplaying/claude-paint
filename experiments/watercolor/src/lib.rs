use serde::{Deserialize, Serialize};
mod fiber_paper;
mod lab_adapter;
pub use lab_adapter::gpu_adapter_name as lab_gpu_adapter_name;
mod rng;
pub mod studio;

pub const TICK_NS: u64 = 62_500_000;
pub const DT: f64 = 0.0625;
pub const PIGMENTS: usize = 3;
pub const CELL_MM: f64 = 0.1;

#[derive(Clone, Copy)]
pub struct Pigment {
    pub name: &'static str,
    pub granulation: f64,
    pub staining: f64,
    pub settling: f64,
    pub k: [f64; 3],
    pub s: [f64; 3],
}

pub const PALETTE: [Pigment; PIGMENTS] = [
    Pigment {
        name: "Ultramarine-like",
        granulation: 0.95,
        staining: 0.08,
        settling: 0.028,
        k: [5.8, 4.0, 0.35],
        s: [0.9, 0.9, 1.2],
    },
    Pigment {
        name: "Phthalo-like",
        granulation: 0.04,
        staining: 0.96,
        settling: 0.013,
        k: [9.5, 1.2, 0.65],
        s: [0.5, 0.7, 0.8],
    },
    Pigment {
        name: "Earth",
        granulation: 0.62,
        staining: 0.3,
        settling: 0.05,
        k: [0.45, 2.3, 5.3],
        s: [1.4, 1.1, 0.85],
    },
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    pub height: Vec<f64>,
    pub sizing: Vec<f64>,
    pub capacity: Vec<f64>,
    pub clump: Vec<f64>,
}

fn noise(seed: u64, x: i64, y: i64) -> f64 {
    let mut z = seed
        ^ (x as u64).wrapping_mul(0x9e3779b97f4a7c15)
        ^ (y as u64).wrapping_mul(0xbf58476d1ce4e5b9);
    z ^= z >> 30;
    z = z.wrapping_mul(0xbf58476d1ce4e5b9);
    z ^= z >> 27;
    z = z.wrapping_mul(0x94d049bb133111eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

fn smooth(seed: u64, x: f64, y: f64) -> f64 {
    let ix = x.floor() as i64;
    let iy = y.floor() as i64;
    let tx = x - x.floor();
    let ty = y - y.floor();
    let tx = tx * tx * (3.0 - 2.0 * tx);
    let ty = ty * ty * (3.0 - 2.0 * ty);
    let a = noise(seed, ix, iy) * (1.0 - tx) + noise(seed, ix + 1, iy) * tx;
    let b = noise(seed, ix, iy + 1) * (1.0 - tx) + noise(seed, ix + 1, iy + 1) * tx;
    a * (1.0 - ty) + b * ty
}

fn correlate(values: &[f64], width: usize, height: usize, radius: usize) -> Vec<f64> {
    let mut rows = vec![0.0; values.len()];
    let mut output = vec![0.0; values.len()];
    for y in 0..height {
        for x in 0..width {
            let mut weight = 0.0;
            for k in -(radius as isize)..=radius as isize {
                let xx = (x as isize + k).clamp(0, width as isize - 1) as usize;
                let w = (radius + 1) as f64 - k.unsigned_abs() as f64;
                rows[y * width + x] += values[y * width + xx] * w;
                weight += w;
            }
            rows[y * width + x] /= weight;
        }
    }
    for y in 0..height {
        for x in 0..width {
            let mut weight = 0.0;
            for k in -(radius as isize)..=radius as isize {
                let yy = (y as isize + k).clamp(0, height as isize - 1) as usize;
                let w = (radius + 1) as f64 - k.unsigned_abs() as f64;
                output[y * width + x] += rows[yy * width + x] * w;
                weight += w;
            }
            output[y * width + x] /= weight;
        }
    }
    output
}

impl Paper {
    pub fn cold_press(width: usize, height: usize, seed: u64) -> Self {
        Self::cold_press_at(width, height, seed, CELL_MM)
    }

    pub fn cold_press_at(width: usize, height: usize, seed: u64, cell_mm: f64) -> Self {
        let mut paper = Self {
            height: Vec::new(),
            sizing: Vec::new(),
            capacity: Vec::new(),
            clump: Vec::new(),
        };
        let support = fiber_paper::Paper {
            grammage: 300.0,
            calender: 0.05,
            felt: Some(fiber_paper::Felt {
                cell_mm: 0.85,
                depth_um: 32.0,
            }),
            ..fiber_paper::Paper::drawing(seed)
        };
        let sheet = fiber_paper::lay(&support, 0, 0, width, height, cell_mm as f32);
        let raw: Vec<_> = sheet.height.iter().map(|v| *v as f64).collect();
        let fine = correlate(
            &raw,
            width,
            height,
            (0.08 / cell_mm).round().max(1.0) as usize,
        );
        let broad = correlate(
            &raw,
            width,
            height,
            (0.5 / cell_mm).round().max(1.0) as usize,
        );
        let gram: Vec<_> = sheet.grammage.iter().map(|v| *v as f64).collect();
        let gram = correlate(
            &gram,
            width,
            height,
            (0.3 / cell_mm).round().max(1.0) as usize,
        );
        for y in 0..height {
            for x in 0..width {
                let i = y * width + x;
                let (x, y) = (x as f64, y as f64);
                let h = (0.5 + 0.36 * ((fine[i] - broad[i]) / 24.0).tanh()).clamp(0.0, 1.0);
                paper.height.push(h);
                paper.sizing.push(
                    0.3 + 0.58 * smooth(seed.wrapping_add(3), x * cell_mm / 1.8, y * cell_mm / 1.8),
                );
                paper.capacity.push(
                    (support.caliper_um() as f64 * support.porosity as f64 / 1000.0
                        * (gram[i] / 300.0))
                        .clamp(0.1, 0.4),
                );
                paper.clump.push(
                    0.65 + 0.7 * smooth(seed.wrapping_add(4), x * cell_mm / 0.3, y * cell_mm / 0.3),
                );
            }
        }
        paper
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Glaze {
    pub coverage: Vec<f64>,
    pub deposited: Vec<[f64; PIGMENTS]>,
    pub bound: Vec<[f64; PIGMENTS]>,
}

impl Glaze {
    fn empty(n: usize) -> Self {
        Self {
            coverage: vec![0.0; n],
            deposited: vec![[0.0; PIGMENTS]; n],
            bound: vec![[0.0; PIGMENTS]; n],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub water_added: f64,
    pub water_evaporated: f64,
    pub water_lifted: f64,
    pub pigment_added: [f64; PIGMENTS],
    pub pigment_lifted: [f64; PIGMENTS],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Watercolor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lab: Option<lab_adapter::LabSheet>,
    pub schema: u32,
    pub cell_mm: f64,
    pub width: usize,
    pub height: usize,
    pub paper: Paper,
    pub water: Vec<f64>,
    pub capillary: Vec<f64>,
    pub suspended: Vec<[f64; PIGMENTS]>,
    pub active: Glaze,
    pub glazes: Vec<Glaze>,
    pub wet_front: Vec<bool>,
    pub flux_x: Vec<f64>,
    pub flux_y: Vec<f64>,
    pub ledger: Ledger,
    pub tick: u64,
    pub residual_ns: u64,
}

#[derive(Debug)]
pub struct Balance {
    pub surface_water: f64,
    pub capillary_water: f64,
    pub suspended: [f64; PIGMENTS],
    pub deposited: [f64; PIGMENTS],
    pub bound: [f64; PIGMENTS],
    pub water_error: f64,
    pub pigment_error: [f64; PIGMENTS],
}

struct Scratch {
    wet_height: Vec<f64>,
    head: Vec<f64>,
    faces: Vec<(usize, usize, bool)>,
    surface_faces: Vec<(usize, usize, bool)>,
    surface_active: Vec<bool>,
    transfers: Vec<(usize, usize, f64, usize, bool, f64)>,
    old_front: Vec<bool>,
    outgoing: Vec<f64>,
    delta: Vec<f64>,
    pigment_delta: Vec<[f64; PIGMENTS]>,
    moves: Vec<(usize, usize, f64)>,
    out: Vec<f64>,
    change: Vec<f64>,
    cap_in: Vec<f64>,
    edge_water: Vec<f64>,
}

impl Scratch {
    fn new(state: &Watercolor) -> Self {
        let n = state.water.len();
        Self {
            wet_height: correlate(
                &state.paper.height,
                state.width,
                state.height,
                (0.15 / state.cell_mm).round().max(1.0) as usize,
            ),
            head: vec![0.0; n],
            faces: Vec::new(),
            surface_faces: Vec::new(),
            surface_active: vec![false; n],
            transfers: Vec::new(),
            old_front: vec![false; n],
            outgoing: vec![0.0; n],
            delta: vec![0.0; n],
            pigment_delta: vec![[0.0; PIGMENTS]; n],
            moves: Vec::new(),
            out: vec![0.0; n],
            change: vec![0.0; n],
            cap_in: vec![0.0; n],
            edge_water: vec![0.0; n],
        }
    }
}

impl Watercolor {
    pub fn new_lab(
        width: usize,
        height: usize,
        seed: u32,
        kind: watercolor_lab_core::paper::PaperKind,
    ) -> Result<Self, String> {
        if !(2..=2400).contains(&width) || !(2..=1600).contains(&height) {
            return Err("paper width must be 2..2400 cells and height 2..1600 cells".into());
        }
        let mut sheet = Self::new_at(2, 2, seed as u64, 0.05);
        sheet.width = width;
        sheet.height = height;
        sheet.schema = 5;
        sheet.lab = Some(lab_adapter::LabSheet::new(
            watercolor_lab_core::Simulation::new(width, height, kind, seed),
        ));
        sheet.lab.as_mut().unwrap().require_gpu()?;
        Ok(sheet)
    }

    pub fn new(width: usize, height: usize, seed: u64) -> Self {
        Self::new_at(width, height, seed, CELL_MM)
    }

    pub fn new_at(width: usize, height: usize, seed: u64, cell_mm: f64) -> Self {
        assert!(width > 1 && height > 1);
        assert!(cell_mm.is_finite() && (0.025..=0.1).contains(&cell_mm));
        let n = width * height;
        Self {
            lab: None,
            schema: 3,
            cell_mm,
            width,
            height,
            paper: Paper::cold_press_at(width, height, seed, cell_mm),
            water: vec![0.0; n],
            capillary: vec![0.0; n],
            suspended: vec![[0.0; PIGMENTS]; n],
            active: Glaze::empty(n),
            glazes: Vec::new(),
            wet_front: vec![false; n],
            flux_x: vec![0.0; n],
            flux_y: vec![0.0; n],
            ledger: Ledger {
                water_added: 0.0,
                water_evaporated: 0.0,
                water_lifted: 0.0,
                pigment_added: [0.0; PIGMENTS],
                pigment_lifted: [0.0; PIGMENTS],
            },
            tick: 0,
            residual_ns: 0,
        }
    }

    pub fn add(&mut self, cell: usize, water: f64, pigment: [f64; PIGMENTS]) {
        self.add_covered(
            cell,
            water,
            pigment,
            if water > 0.0 || pigment.iter().any(|v| *v > 0.0) {
                1.0
            } else {
                0.0
            },
        );
    }

    pub fn add_covered(
        &mut self,
        cell: usize,
        water: f64,
        pigment: [f64; PIGMENTS],
        coverage: f64,
    ) {
        assert!(water.is_finite() && water >= 0.0);
        assert!(pigment.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(coverage.is_finite() && (0.0..=1.0).contains(&coverage));
        self.active.coverage[cell] = self.active.coverage[cell].max(coverage);
        self.water[cell] += water;
        self.wet_front[cell] |= water > 0.0;
        self.ledger.water_added += water;
        for (p, amount) in pigment.iter().enumerate() {
            self.suspended[cell][p] += amount;
            self.ledger.pigment_added[p] += amount;
        }
    }

    pub fn dry_contact(&mut self, cell: usize, load: [f64; PIGMENTS], pressure: f64) {
        let contact = ((self.paper.height[cell] - (0.67 - pressure * 0.25)) * 12.0).clamp(0.0, 1.0);
        self.active.coverage[cell] = self.active.coverage[cell].max(contact);
        assert!(load.iter().all(|v| v.is_finite() && *v >= 0.0));
        for (p, amount) in load.iter().enumerate() {
            let m = amount * contact;
            self.active.deposited[cell][p] += m;
            self.ledger.pigment_added[p] += m;
        }
    }

    pub fn dry_contact_directional(
        &mut self,
        cell: usize,
        load: [f64; PIGMENTS],
        pressure: f64,
        direction: [f64; 2],
    ) {
        assert!(load.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(pressure.is_finite() && (0.0..=1.0).contains(&pressure));
        let norm = direction[0].hypot(direction[1]);
        assert!(norm.is_finite() && norm > 0.0);
        let mut contact = 0.0;
        let mut weight = 0.0;
        for step in 0..9 {
            let distance = step as f64 * 0.075 / self.cell_mm;
            let x = (cell % self.width) as f64 - direction[0] / norm * distance;
            let y = (cell / self.width) as f64 - direction[1] / norm * distance;
            let x = x.clamp(0.0, (self.width - 1) as f64);
            let y = y.clamp(0.0, (self.height - 1) as f64);
            let ix = x.floor() as usize;
            let iy = y.floor() as usize;
            let fx = x - ix as f64;
            let fy = y - iy as f64;
            let mut tooth = 0.0;
            for (yy, wy) in [(iy, 1.0 - fy), ((iy + 1).min(self.height - 1), fy)] {
                for (xx, wx) in [(ix, 1.0 - fx), ((ix + 1).min(self.width - 1), fx)] {
                    tooth += self.paper.height[yy * self.width + xx] * wx * wy;
                }
            }
            let reach = (0.6 / self.cell_mm).round() as isize;
            let mut datum = 0.0;
            for (dx, dy) in [
                (-reach, -reach),
                (0, -reach),
                (reach, -reach),
                (-reach, 0),
                (reach, 0),
                (-reach, reach),
                (0, reach),
                (reach, reach),
            ] {
                let xx = (ix as isize + dx).clamp(0, self.width as isize - 1) as usize;
                let yy = (iy as isize + dy).clamp(0, self.height as isize - 1) as usize;
                datum += self.paper.height[yy * self.width + xx] / 8.0;
            }
            let t = ((tooth - datum - (0.035 - pressure * 0.06)) / 0.10).clamp(0.0, 1.0);
            let w = (-distance * self.cell_mm / 0.25).exp();
            contact += t * t * (3.0 - 2.0 * t) * w;
            weight += w;
        }
        contact /= weight;
        let x = (cell % self.width) as f64 * self.cell_mm;
        let y = (cell / self.width) as f64 * self.cell_mm;
        let along = (direction[0] * x + direction[1] * y) / norm;
        let across = (-direction[1] * x + direction[0] * y) / norm;
        let mut filament = 0.0_f64;
        for sample in 0..4 {
            let cross = across + ((sample as f64 + 0.5) / 4.0 - 0.5) * self.cell_mm;
            let track = (cross / 0.14).floor() as i64;
            let mut hit = 0.0_f64;
            for strand in track - 1..=track + 1 {
                let wander = 0.036 * (smooth(731 ^ strand as u64, along / 1.5, 0.0) - 0.5);
                let center =
                    (strand as f64 + 0.5) * 0.14 + 0.06 * (noise(732, strand, 0) - 0.5) + wander;
                let radius = 0.03 + 0.02 * noise(733, strand, 0);
                let t = (1.0 - (cross - center).abs() / radius).clamp(0.0, 1.0);
                let load = 0.35 + 0.65 * smooth(734 ^ strand as u64, along / 2.5, 0.0);
                hit = hit.max(t * t * (3.0 - 2.0 * t) * load);
            }
            filament += hit * 0.25;
        }
        contact *= filament;
        self.active.coverage[cell] = self.active.coverage[cell].max(contact);
        for (p, amount) in load.iter().enumerate() {
            let m = amount * contact;
            self.active.deposited[cell][p] += m;
            self.ledger.pigment_added[p] += m;
        }
    }

    pub fn wait_seconds(&mut self, seconds: f64) {
        assert!(seconds.is_finite() && (0.0..=1e9).contains(&seconds));
        self.wait_ns((seconds * 1e9).round() as u64);
    }

    pub fn wait_ns(&mut self, ns: u64) {
        self.advance(ns, 0, |_| {});
    }

    pub fn wait_ns_observed(&mut self, ns: u64, every_ticks: u64, observer: impl FnMut(&Self)) {
        assert!(every_ticks > 0);
        self.advance(ns, every_ticks, observer);
    }

    fn advance(&mut self, ns: u64, every_ticks: u64, mut observer: impl FnMut(&Self)) {
        let total = self.residual_ns.checked_add(ns).expect("time overflow");
        let steps = total / TICK_NS;
        let residual = total % TICK_NS;
        self.residual_ns = 0;
        if self.lab.is_some() {
            for _ in 0..steps {
                if let Some(lab) = &mut self.lab {
                    lab.advance_tick();
                }
                self.tick += 1;
                if every_ticks > 0 && self.tick.is_multiple_of(every_ticks) {
                    observer(self);
                }
            }
            self.residual_ns = residual;
            return;
        }
        if every_ticks == 0
            && self.water.iter().all(|v| *v == 0.0)
            && self.capillary.iter().all(|v| *v == 0.0)
            && self.suspended.iter().flatten().all(|v| *v == 0.0)
        {
            self.tick = self.tick.checked_add(steps).expect("clock overflow");
            self.residual_ns = residual;
            return;
        }
        let mut scratch = Scratch::new(self);
        for done in 0..steps {
            if !self.step(&mut scratch) && every_ticks == 0 {
                self.tick = self
                    .tick
                    .checked_add(steps - done - 1)
                    .expect("clock overflow");
                break;
            }
            if every_ticks > 0 && self.tick.is_multiple_of(every_ticks) {
                observer(self);
            }
        }
        self.residual_ns = residual;
    }

    pub fn snapshot(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }

    pub fn restore(bytes: &[u8]) -> Result<Self, String> {
        let state: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        state.validate()?;
        Ok(state)
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(lab) = &self.lab {
            lab.validate(self.width, self.height)?;
            if self.schema == 5 {
                if !(2..=2400).contains(&self.width)
                    || !(2..=1600).contains(&self.height)
                    || self.cell_mm != 0.05
                    || self.residual_ns >= TICK_NS
                    || !self.glazes.is_empty()
                {
                    return Err("invalid cell-based Lab sheet".into());
                }
                return Ok(());
            }
        }
        let state = self;
        let n = state
            .width
            .checked_mul(state.height)
            .ok_or("grid overflow")?;
        if !matches!((state.schema, state.lab.is_some()), (3, false) | (4, true))
            || !state.cell_mm.is_finite()
            || !(0.025..=0.1).contains(&state.cell_mm)
            || state.width < 2
            || state.height < 2
            || state.residual_ns >= TICK_NS
            || [
                &state.water,
                &state.capillary,
                &state.flux_x,
                &state.flux_y,
                &state.paper.height,
                &state.paper.sizing,
                &state.paper.capacity,
                &state.paper.clump,
            ]
            .iter()
            .any(|v| v.len() != n || v.iter().any(|x| !x.is_finite()))
            || state.wet_front.len() != n
            || state.suspended.len() != n
            || std::iter::once(&state.active)
                .chain(state.glazes.iter())
                .any(|g| {
                    g.coverage.len() != n
                        || g.coverage
                            .iter()
                            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                        || g.deposited.len() != n
                        || g.bound.len() != n
                        || g.deposited
                            .iter()
                            .chain(&g.bound)
                            .flatten()
                            .any(|v| !v.is_finite() || *v < 0.0)
                })
            || state
                .suspended
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || *v < 0.0)
            || state.water.iter().chain(&state.capillary).any(|v| *v < 0.0)
            || state.paper.capacity.iter().any(|v| *v <= 0.0)
            || state
                .paper
                .height
                .iter()
                .chain(&state.paper.sizing)
                .any(|v| !(0.0..=1.0).contains(v))
            || state.paper.clump.iter().any(|v| *v < 0.0)
            || state
                .capillary
                .iter()
                .zip(&state.paper.capacity)
                .any(|(v, c)| *v > c + 1e-12)
            || [
                state.ledger.water_added,
                state.ledger.water_evaporated,
                state.ledger.water_lifted,
            ]
            .iter()
            .chain(&state.ledger.pigment_added)
            .chain(&state.ledger.pigment_lifted)
            .any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err("invalid watercolor state".into());
        }
        Ok(())
    }

    fn faces(&self, faces: &mut Vec<(usize, usize, bool)>) {
        faces.clear();
        for i in 0..self.water.len() {
            for (j, horizontal) in [(i + 1, true), (i + self.width, false)] {
                if (horizontal && i % self.width + 1 == self.width) || j >= self.water.len() {
                    continue;
                }
                if self.water[i] != 0.0
                    || self.water[j] != 0.0
                    || self.capillary[i] != 0.0
                    || self.capillary[j] != 0.0
                {
                    faces.push((i, j, horizontal));
                }
            }
        }
    }

    fn step(&mut self, scratch: &mut Scratch) -> bool {
        let wet = self.water.iter().any(|v| *v > 0.0);
        let pore = self.capillary.iter().any(|v| *v > 0.0);
        let surface = wet || self.suspended.iter().flatten().any(|v| *v > 0.0);
        let active = surface || pore;
        if active {
            let substeps = if wet {
                let depth = self.water.iter().copied().fold(0.0_f64, f64::max);
                let stiffness = 780.0 * (CELL_MM / self.cell_mm).powi(2) * (depth * 2.2).max(0.7);
                ((DT * stiffness.sqrt() / 0.55).ceil() as usize)
                    .max(4)
                    .next_power_of_two()
            } else {
                1
            };
            for _ in 0..substeps {
                self.solve_substep(DT / substeps as f64, scratch, surface);
            }
        }
        self.tick += 1;
        active
    }

    fn solve_substep(&mut self, dt: f64, scratch: &mut Scratch, surface: bool) {
        let n = self.water.len();
        let Scratch {
            wet_height,
            head,
            faces,
            surface_faces,
            surface_active,
            transfers,
            old_front,
            outgoing,
            delta,
            pigment_delta,
            moves,
            out,
            change,
            cap_in,
            edge_water,
        } = scratch;
        self.faces(faces);
        if surface {
            surface_faces.clear();
            surface_active.fill(false);
            for &(i, j, horizontal) in faces.iter() {
                if self.water[i] > 0.0 || self.water[j] > 0.0 {
                    surface_faces.push((i, j, horizontal));
                    surface_active[i] = true;
                    surface_active[j] = true;
                } else if horizontal {
                    self.flux_x[i] = 0.0;
                } else {
                    self.flux_y[i] = 0.0;
                }
            }
            old_front.clone_from(&self.wet_front);
            let reach = (0.15 / self.cell_mm).round().max(1.0) as isize;
            for (i, head) in head.iter_mut().enumerate() {
                if !surface_active[i] {
                    continue;
                }
                let x = (i % self.width) as isize;
                let y = (i / self.width) as isize;
                let mut neighbor_wet = 1.0_f64;
                for (dx, dy) in [(-reach, 0), (reach, 0), (0, -reach), (0, reach)] {
                    let xx = x + dx;
                    let yy = y + dy;
                    if xx >= 0 && yy >= 0 && xx < self.width as isize && yy < self.height as isize {
                        let j = yy as usize * self.width + xx as usize;
                        neighbor_wet = neighbor_wet.min(self.active.coverage[j]);
                    }
                }
                let pin = if old_front[i] {
                    1.0 - neighbor_wet
                } else {
                    0.0
                };
                *head = self.water[i] + 0.025 * wet_height[i]
                    - 0.06 * pin * 0.02 / (self.water[i] + 0.02);
            }
            transfers.clear();
            for &(i, j, horizontal) in surface_faces.iter() {
                if self.capillary[j] / self.paper.capacity[j] > 0.001
                    && old_front[i]
                    && self.water[i] > 0.22
                {
                    self.wet_front[j] = true;
                }
                if self.capillary[i] / self.paper.capacity[i] > 0.001
                    && old_front[j]
                    && self.water[j] > 0.22
                {
                    self.wet_front[i] = true;
                }
                let previous = if horizontal {
                    self.flux_x[i]
                } else {
                    self.flux_y[i]
                };
                let head_i = head[i];
                let head_j = head[j];
                let depth = (self.water[i] + self.water[j]) * 0.5;
                let flux = if old_front[i] && old_front[j] {
                    let mobility = (depth / 0.008).clamp(0.0, 1.0).powi(2);
                    let sizing = (self.paper.sizing[i] + self.paper.sizing[j]) * 0.5;
                    let tooth = (wet_height[i] + wet_height[j]) * 0.5;
                    let pore = (self.paper.capacity[i] + self.paper.capacity[j]) / 0.56;
                    let permeability = (2.0
                        * (0.15 + 2.3 * (1.0 - sizing).powi(2))
                        * (0.3 + 1.4 * (1.0 - tooth))
                        * pore.clamp(0.6, 1.4))
                    .clamp(0.12, 2.2);
                    let permeability = if depth < 0.06 {
                        permeability * (-0.9 * (tooth - 0.5) * (1.0 - depth / 0.06)).exp()
                    } else {
                        permeability
                    };
                    let concentration = (self.suspended[i].iter().sum::<f64>()
                        + self.suspended[j].iter().sum::<f64>())
                        / (self.water[i] + self.water[j]).max(0.001);
                    let viscosity = 1.0 / (1.0 + 45.0 * concentration);
                    (-14.0 * dt).exp() * mobility * previous
                        + dt * 780.0
                            * (CELL_MM / self.cell_mm).powi(2)
                            * depth
                            * mobility
                            * permeability
                            * viscosity
                            * (head_i - head_j)
                } else {
                    0.0
                };
                if horizontal {
                    self.flux_x[i] = flux;
                } else {
                    self.flux_y[i] = flux;
                }
                if flux > 0.0 {
                    transfers.push((i, j, flux * dt, i, horizontal, 1.0));
                } else if flux < 0.0 {
                    transfers.push((j, i, -flux * dt, i, horizontal, -1.0));
                }
            }
            outgoing.fill(0.0);
            for &(i, _, amount, _, _, _) in transfers.iter() {
                outgoing[i] += amount;
            }
            delta.fill(0.0);
            pigment_delta.fill([0.0; PIGMENTS]);
            for &(i, j, requested, face, horizontal, sign) in transfers.iter() {
                let amount = requested * (0.35 * self.water[i] / outgoing[i].max(1e-30)).min(1.0);
                if horizontal {
                    self.flux_x[face] = sign * amount / dt;
                } else {
                    self.flux_y[face] = sign * amount / dt;
                }
                delta[i] -= amount;
                delta[j] += amount;
                for (p, mass) in self.suspended[i].iter().enumerate() {
                    let moved = mass * amount / self.water[i].max(1e-30);
                    pigment_delta[i][p] -= moved;
                    pigment_delta[j][p] += moved;
                    if moved > 0.0 && self.active.coverage[j] == 0.0 {
                        self.active.coverage[j] = self.active.coverage[i].max(0.05);
                    }
                }
            }
            for i in 0..n {
                if !surface_active[i] {
                    continue;
                }
                self.water[i] = (self.water[i] + delta[i]).max(0.0);
                for (p, delta) in pigment_delta[i].iter().enumerate() {
                    self.suspended[i][p] = (self.suspended[i][p] + delta).max(0.0);
                }
            }
            for (p, properties) in PALETTE.iter().enumerate() {
                moves.clear();
                out.fill(0.0);
                for &(i, j, _) in surface_faces.iter() {
                    if self.water[i] < 1e-7 || self.water[j] < 1e-7 {
                        continue;
                    }
                    let ci = self.suspended[i][p] / self.water[i];
                    let cj = self.suspended[j][p] / self.water[j];
                    let diff = dt
                        * (CELL_MM / self.cell_mm).powi(2)
                        * self.water[i].min(self.water[j])
                        * (0.18 + 0.45 * (1.0 - properties.granulation))
                        * (ci - cj);
                    let (from, to, m) = if diff >= 0.0 {
                        (i, j, diff)
                    } else {
                        (j, i, -diff)
                    };
                    if m != 0.0 {
                        out[from] += m;
                        moves.push((from, to, m));
                    }
                }
                change.fill(0.0);
                for (i, j, requested) in moves.drain(..) {
                    let moved = requested * (self.suspended[i][p] / out[i].max(1e-30)).min(1.0);
                    change[i] -= moved;
                    change[j] += moved;
                    if moved > 0.0 && self.active.coverage[j] == 0.0 {
                        self.active.coverage[j] = self.active.coverage[i].max(0.05);
                    }
                }
                for (i, d) in change.iter().enumerate() {
                    if !surface_active[i] {
                        continue;
                    }
                    self.suspended[i][p] = (self.suspended[i][p] + d).max(0.0);
                }
            }
        } else {
            self.flux_x.fill(0.0);
            self.flux_y.fill(0.0);
        }
        change.fill(0.0);
        moves.clear();
        out.fill(0.0);
        cap_in.fill(0.0);
        for &(i, j, _) in faces.iter() {
            let d = dt
                * 0.14
                * (CELL_MM / self.cell_mm).powi(2)
                * (self.capillary[i] / self.paper.capacity[i]
                    - self.capillary[j] / self.paper.capacity[j]);
            let (a, b, m) = if d >= 0.0 { (i, j, d) } else { (j, i, -d) };
            if m != 0.0 {
                out[a] += m;
                cap_in[b] += m;
                moves.push((a, b, m));
            }
        }
        for (i, j, m) in moves.drain(..) {
            let limit = (self.capillary[i] / out[i].max(1e-30))
                .min(1.0)
                .min((self.paper.capacity[j] - self.capillary[j]) / cap_in[j].max(1e-30));
            let moved = m * limit.max(0.0);
            change[i] -= moved;
            change[j] += moved;
        }
        for (i, change) in change.iter().enumerate() {
            self.capillary[i] += change;
        }
        old_front.clone_from(&self.wet_front);
        edge_water.clone_from(&self.water);
        for i in 0..n {
            if self.water[i] == 0.0
                && self.capillary[i] == 0.0
                && self.suspended[i] == [0.0; PIGMENTS]
            {
                self.wet_front[i] = false;
                continue;
            }
            let before = self.water[i];
            let saturation = self.capillary[i] / self.paper.capacity[i];
            let uptake = (dt * 0.016 * (1.0 - self.paper.sizing[i]) * (1.0 - saturation))
                .min(self.water[i])
                .min((self.paper.capacity[i] - self.capillary[i]).max(0.0));
            self.water[i] -= uptake;
            self.capillary[i] += uptake;
            let mut edge = 0.0;
            let x = i % self.width;
            let y = i / self.width;
            let reach = (0.2 / self.cell_mm).round().max(1.0) as isize;
            for (dx, dy) in [(-reach, 0), (reach, 0), (0, -reach), (0, reach)] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx < 0 || ny < 0 || nx >= self.width as isize || ny >= self.height as isize {
                    edge += 0.25;
                } else {
                    let j = ny as usize * self.width + nx as usize;
                    edge += if !old_front[j] {
                        0.25
                    } else {
                        0.25 * (1.0 - edge_water[j] / edge_water[i].max(1e-30)).clamp(0.0, 1.0)
                    };
                }
            }
            let evap = (dt
                * 0.0035
                * (0.75 + 0.5 * self.paper.sizing[i])
                * (1.0 + edge * 16.0 * (self.water[i] / 0.004).clamp(0.0, 1.0)))
            .min(self.water[i]);
            self.water[i] -= evap;
            let cap_evap = (dt
                * 0.0018
                * (0.7 + self.paper.sizing[i])
                * (self.capillary[i] / self.paper.capacity[i]).sqrt())
            .min(self.capillary[i]);
            self.capillary[i] -= cap_evap;
            self.ledger.water_evaporated += evap + cap_evap;
            let wet = (self.water[i] / 0.035).clamp(0.0, 1.0);
            let mut speed = self.flux_x[i].abs() + self.flux_y[i].abs();
            if x > 0 {
                speed += self.flux_x[i - 1].abs();
            }
            if y > 0 {
                speed += self.flux_y[i - self.width].abs();
            }
            let speed = (speed / self.water[i].max(0.01)).min(8.0);
            let deposited = std::iter::once(&self.active)
                .chain(&self.glazes)
                .map(|g| g.deposited[i].iter().sum::<f64>() + g.bound[i].iter().sum::<f64>())
                .sum::<f64>();
            let relief = 0.06 / (self.water[i] + 0.06) * 0.002 / (deposited + 0.002);
            for (p, pigment) in PALETTE.iter().enumerate() {
                if self.suspended[i][p] == 0.0
                    && self.active.deposited[i][p] == 0.0
                    && self.glazes.iter().all(|g| g.deposited[i][p] == 0.0)
                {
                    continue;
                }
                let room = (pigment.staining
                    * (self.active.deposited[i][p] + self.active.bound[i][p])
                    - self.active.bound[i][p])
                    .max(0.0);
                if self.suspended[i][p] == 0.0 && wet == 0.0 && room == 0.0 {
                    continue;
                }
                let valley = 1.0 + 0.95 * ((0.5 - wet_height[i]) / 0.08).tanh() * relief;
                let rate = pigment.settling
                    * (0.22 + pigment.granulation * valley + 1.4 * (1.0 - wet))
                    + 1.8 * pigment.staining.powi(3);
                let dry_capture = if before > 0.0 {
                    (1.0 - self.water[i] / before) * 0.003 / (before + 0.003)
                } else {
                    1.0
                };
                let adsorbed = if self.water[i] == 0.0 {
                    self.suspended[i][p]
                } else {
                    self.suspended[i][p] * (1.0 - (1.0 - dry_capture) * (-rate * dt).exp())
                };
                self.suspended[i][p] -= adsorbed;
                self.active.deposited[i][p] += adsorbed;
                let binding_room = (pigment.staining
                    * (self.active.deposited[i][p] + self.active.bound[i][p])
                    - self.active.bound[i][p])
                    .max(0.0);
                let bind = (self.active.deposited[i][p]
                    * (1.0
                        - (-dt
                            * pigment.staining
                            * 0.8
                            * (0.3 + 1.0 - wet)
                            * (self.capillary[i] / 0.02 + wet).clamp(0.0, 1.0))
                        .exp()))
                .min(binding_room);
                self.active.deposited[i][p] -= bind;
                self.active.bound[i][p] += bind;
                let released = self.active.deposited[i][p]
                    * (1.0 - (-dt * (0.035 + 0.3 * speed) * wet * (1.0 - pigment.staining)).exp());
                self.active.deposited[i][p] -= released;
                self.suspended[i][p] += released;
                for glaze in &mut self.glazes {
                    let rewet = glaze.deposited[i][p]
                        * (1.0 - (-dt * 0.11 * wet * (1.0 - pigment.staining)).exp());
                    glaze.deposited[i][p] -= rewet;
                    self.suspended[i][p] += rewet;
                }
            }
            if self.water[i] < 1e-10 && self.capillary[i] < 1e-10 {
                self.wet_front[i] = false;
            }
        }
    }

    pub fn finish_glaze(&mut self) -> Result<(), &'static str> {
        if let Some(lab) = &self.lab {
            return if lab.is_dry() {
                Ok(())
            } else {
                Err("glaze is still wet")
            };
        }
        if self.water.iter().chain(&self.capillary).any(|v| *v > 1e-10)
            || self.suspended.iter().flatten().any(|v| *v > 1e-10)
        {
            return Err("glaze is still wet");
        }
        self.glazes.push(std::mem::replace(
            &mut self.active,
            Glaze::empty(self.water.len()),
        ));
        Ok(())
    }

    pub fn lift(&mut self, cell: usize, contact: f64) {
        assert!(contact.is_finite() && (0.0..=1.0).contains(&contact));
        let wet = (self.water[cell] / 0.025).clamp(0.0, 1.0);
        let water = self.water[cell] * contact * 0.75;
        self.water[cell] -= water;
        self.ledger.water_lifted += water;
        for (p, pigment) in PALETTE.iter().enumerate() {
            let suspension = self.suspended[cell][p] * contact * 0.75;
            self.suspended[cell][p] -= suspension;
            let mut removed = suspension;
            for glaze in std::iter::once(&mut self.active).chain(self.glazes.iter_mut()) {
                let loose = glaze.deposited[cell][p] * wet * contact * 0.8;
                let bound = glaze.bound[cell][p] * wet * contact * (1.0 - pigment.staining) * 0.12;
                glaze.deposited[cell][p] -= loose;
                glaze.bound[cell][p] -= bound;
                removed += loose + bound;
            }
            self.ledger.pigment_lifted[p] += removed;
        }
    }

    pub fn balance(&self) -> Balance {
        let mut balance = Balance {
            surface_water: self.water.iter().sum(),
            capillary_water: self.capillary.iter().sum(),
            suspended: [0.0; PIGMENTS],
            deposited: [0.0; PIGMENTS],
            bound: [0.0; PIGMENTS],
            water_error: 0.0,
            pigment_error: [0.0; PIGMENTS],
        };
        for i in 0..self.water.len() {
            for p in 0..PIGMENTS {
                balance.suspended[p] += self.suspended[i][p];
                for glaze in std::iter::once(&self.active).chain(self.glazes.iter()) {
                    balance.deposited[p] += glaze.deposited[i][p];
                    balance.bound[p] += glaze.bound[i][p];
                }
            }
        }
        balance.water_error = balance.surface_water
            + balance.capillary_water
            + self.ledger.water_evaporated
            + self.ledger.water_lifted
            - self.ledger.water_added;
        for p in 0..PIGMENTS {
            balance.pigment_error[p] = balance.suspended[p]
                + balance.deposited[p]
                + balance.bound[p]
                + self.ledger.pigment_lifted[p]
                - self.ledger.pigment_added[p];
        }
        balance
    }

    pub fn rgb(&self, raking: bool) -> Vec<u8> {
        if raking {
            self.rgb_lit(135.0, 25.0, 1.0)
        } else {
            self.rgb_lit(115.0, 55.0, 1.0)
        }
    }

    pub fn rgb_color(&self) -> Vec<u8> {
        if let Some(lab) = &self.lab {
            return lab.project(self.cell_mm, None);
        }
        self.project(None)
    }

    pub fn rgb_lit(&self, azimuth: f64, elevation: f64, intensity: f64) -> Vec<u8> {
        assert!(azimuth.is_finite() && elevation.is_finite() && (1.0..=90.0).contains(&elevation));
        assert!(intensity.is_finite() && intensity >= 0.0);
        if let Some(lab) = &self.lab {
            return lab.project(
                self.cell_mm,
                Some((azimuth.to_radians(), elevation.to_radians(), intensity)),
            );
        }
        self.project(Some((
            azimuth.to_radians(),
            elevation.to_radians(),
            intensity,
        )))
    }

    fn project(&self, light: Option<(f64, f64, f64)>) -> Vec<u8> {
        let mut image = Vec::with_capacity(self.water.len() * 3);
        for i in 0..self.water.len() {
            let mut reflectance = [0.92, 0.90, 0.85];
            for glaze in &self.glazes {
                let mass = std::array::from_fn(|p| glaze.deposited[i][p] + glaze.bound[i][p]);
                let coverage = glaze.coverage[i];
                if coverage > 0.0 {
                    let covered = compose_km(reflectance, mass.map(|v| v / coverage));
                    reflectance = std::array::from_fn(|c| {
                        reflectance[c] * (1.0 - coverage) + covered[c] * coverage
                    });
                }
            }
            let mass = std::array::from_fn(|p| {
                self.active.deposited[i][p] + self.active.bound[i][p] + self.suspended[i][p]
            });
            let coverage = self.active.coverage[i];
            if coverage > 0.0 {
                let covered = compose_km(reflectance, mass.map(|v| v / coverage));
                reflectance = std::array::from_fn(|c| {
                    reflectance[c] * (1.0 - coverage) + covered[c] * coverage
                });
            }
            let x = i % self.width;
            let y = i / self.width;
            let left = y * self.width + x.saturating_sub(1);
            let right = y * self.width + (x + 1).min(self.width - 1);
            let up = y.saturating_sub(1) * self.width + x;
            let down = (y + 1).min(self.height - 1) * self.width + x;
            let dx = self.paper.height[right] - self.paper.height[left];
            let dy = self.paper.height[down] - self.paper.height[up];
            let shade = if let Some((azimuth, elevation, intensity)) = light {
                let nx = -0.025 * dx / (2.0 * self.cell_mm);
                let ny = -0.025 * dy / (2.0 * self.cell_mm);
                let dot = (nx * azimuth.cos() * elevation.cos()
                    + ny * azimuth.sin() * elevation.cos()
                    + elevation.sin())
                    / (1.0 + nx * nx + ny * ny).sqrt();
                intensity * (0.45 + 0.55 * dot.max(0.0) / elevation.sin())
            } else {
                1.0
            };
            for c in reflectance {
                let linear = (c * shade).clamp(0.0, 1.0);
                let srgb = if linear <= 0.0031308 {
                    12.92 * linear
                } else {
                    1.055 * linear.powf(1.0 / 2.4) - 0.055
                };
                image.push((srgb * 255.0).round() as u8);
            }
        }
        image
    }
}

pub fn compose_km(base: [f64; 3], mass: [f64; PIGMENTS]) -> [f64; 3] {
    std::array::from_fn(|c| {
        let k: f64 = (0..PIGMENTS)
            .map(|p| PALETTE[p].k[c] * mass[p] * 30.0)
            .sum();
        let s: f64 = (0..PIGMENTS)
            .map(|p| PALETTE[p].s[c] * mass[p] * 30.0)
            .sum();
        if s < 1e-14 {
            return base[c] * (-2.0 * k).exp();
        }
        let a = 1.0 + k / s;
        let b = (a * a - 1.0).sqrt();
        let z = b * s;
        let e = (-2.0 * z).exp();
        let denom = a * (1.0 - e) + b * (1.0 + e);
        let r = (1.0 - e) / denom;
        let t = 2.0 * b * (-z).exp() / denom;
        r + t * t * base[c] / (1.0 - r * base[c]).max(1e-14)
    })
}

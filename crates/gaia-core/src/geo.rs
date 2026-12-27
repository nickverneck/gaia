//! WGS84. Degrees and metres. ECEF and frame arithmetic always use f64.
use geographiclib_rs::{DirectGeodesic, Geodesic, InverseGeodesic};
use glam::{DMat3, DQuat, DVec3};
use serde::{Deserialize, Serialize};

const A: f64 = 6378137.;
const F: f64 = 1. / 298.257223563;
const E2: f64 = F * (2. - F);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Geo {
    pub lat: f64,
    pub lon: f64,
    pub h: f64,
}

/// Terms shared by all vertices on a geodetic grid row.
pub(crate) struct Latitude {
    sin: f64,
    cos: f64,
    radius: f64,
}

impl Latitude {
    pub fn new(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self {
            sin,
            cos,
            radius: A / (1. - E2 * sin * sin).sqrt(),
        }
    }

    pub fn ecef(&self, (y, x): (f64, f64), height: f64) -> DVec3 {
        let r = (self.radius + height) * self.cos;
        DVec3::new(r * x, r * y, (self.radius * (1. - E2) + height) * self.sin)
    }
}

/// Reuse one f64 tangent frame across all vertices relative to the same origin.
pub(crate) struct LocalFrame {
    pivot: DVec3,
    basis: DMat3,
}

impl LocalFrame {
    pub fn new(origin: Geo) -> Self {
        Self {
            pivot: origin.ecef(),
            basis: origin.enu_frame().transpose(),
        }
    }

    pub fn local(&self, point: DVec3) -> [f32; 3] {
        let v = self.basis * (point - self.pivot);
        [v.x as f32, v.z as f32, -v.y as f32]
    }
}

impl Geo {
    /// h is ellipsoid height. See the compiler notes for local sea-level visualization.
    pub fn new(lat: f64, lon: f64, h: f64) -> Self {
        Self {
            lat,
            lon: if (-180.0..180.0).contains(&lon) {
                lon
            } else {
                (lon + 180.).rem_euclid(360.) - 180.
            },
            h,
        }
    }
    pub fn valid(self) -> bool {
        self.lat.abs() <= 90. && self.lon.abs() <= 180. && self.h.is_finite()
    }
    pub fn ecef(self) -> DVec3 {
        Latitude::new(self.lat).ecef(self.lon.to_radians().sin_cos(), self.h)
    }
    /// For terrestrial and orbital positions. The centre has no unique frame.
    pub fn from_ecef(p: DVec3) -> Option<Self> {
        if !p.is_finite() || p.length() < A * 0.5 {
            return None;
        }
        let r = p.x.hypot(p.y);
        let mut phi = p.z.atan2(r * (1. - E2));
        for _ in 0..8 {
            let s = phi.sin();
            phi = (p.z + E2 * A * s / (1. - E2 * s * s).sqrt()).atan2(r);
        }
        let (s, c) = phi.sin_cos();
        let h = r * c + p.z * s - A * (1. - E2 * s * s).sqrt();
        Some(Self::new(phi.to_degrees(), p.y.atan2(p.x).to_degrees(), h))
    }
    /// Basis columns map ENU to ECEF.
    pub fn enu_frame(self) -> DMat3 {
        let (s, c) = self.lat.to_radians().sin_cos();
        let (y, x) = self.lon.to_radians().sin_cos();
        DMat3::from_cols(
            DVec3::new(-y, x, 0.),
            DVec3::new(-s * x, -s * y, c),
            DVec3::new(c * x, c * y, s),
        )
    }
    pub fn enu(self, origin: Self) -> DVec3 {
        origin.enu_frame().transpose() * (self.ecef() - origin.ecef())
    }
    pub fn local(self, origin: Self) -> [f32; 3] {
        LocalFrame::new(origin).local(self.ecef())
    }
    pub fn orientation(self, origin: Self) -> [f32; 4] {
        let eus = |p: Self| {
            let m = p.enu_frame();
            DMat3::from_cols(m.x_axis, m.z_axis, -m.y_axis)
        };
        DQuat::from_mat3(&(eus(origin).transpose() * eus(self)))
            .as_quat()
            .to_array()
    }
    pub fn distance(self, to: Self) -> f64 {
        Geodesic::wgs84().inverse(self.lat, self.lon, to.lat, to.lon)
    }
    /// Geodesic displacement keeps constant altitude when moving horizontally.
    pub fn offset(self, east: f64, north: f64, up: f64) -> Self {
        let (lat, lon): (f64, f64) = Geodesic::wgs84().direct(
            self.lat,
            self.lon,
            east.atan2(north).to_degrees(),
            east.hypot(north),
        );
        Self::new(lat, lon, self.h + up)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}
impl Bounds {
    pub fn valid(self) -> bool {
        self.west.abs() <= 180.
            && self.east.abs() <= 180.
            && self.west != self.east
            && self.south >= -90.
            && self.north <= 90.
            && self.north > self.south
            && self.west - self.east < 360.
    }
    pub fn uv(self, p: Geo) -> Option<[f64; 2]> {
        if !self.valid() || !p.valid() {
            return None;
        }
        let mut dx = (p.lon - self.west).rem_euclid(360.);
        if dx > 360. - 1e-10 {
            dx = 0.;
        }
        let width = if self.east > self.west {
            self.east - self.west
        } else {
            360. + self.east - self.west
        };
        let u = dx / width;
        let v = (self.north - p.lat) / (self.north - self.south);
        (u <= 1. + 1e-10 && (-1e-10..=1. + 1e-10).contains(&v))
            .then(|| [u.min(1.), v.clamp(0., 1.)])
    }
}

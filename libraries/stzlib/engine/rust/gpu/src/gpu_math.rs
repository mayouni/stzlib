//! f32 graphics math: engine/src/gpu_math.zig at stzlib 9f08c4dec (GR3), part B of GPU-SPLIT-01 -- vectors, 4x4
//! matrices, quaternions, transforms and cameras, in f32, deliberately apart from the f64 solver tier.
//!
//! Layout contract: COLUMN-MAJOR, matching WGSL's `mat4x4<f32>`: element (row r, column c) lives at m[c*4 + r];
//! vectors are columns and the product is `M * v`. Depth convention: WebGPU's, clip z in [0, 1], right-handed eye space
//! looking down -Z.
//!
//! The arithmetic is the Zig's, in f32 and in its order; square roots are exact in both, and the sines, cosines and
//! tangents are the standard library's (the Zig's builtins), which may differ in the last bit of an f32.
use stz_zmath::ZigMath32;

/// A 3-vector of f32.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }

    pub fn add(self, b: Vec3) -> Vec3 {
        Vec3 { x: self.x + b.x, y: self.y + b.y, z: self.z + b.z }
    }

    pub fn sub(self, b: Vec3) -> Vec3 {
        Vec3 { x: self.x - b.x, y: self.y - b.y, z: self.z - b.z }
    }

    pub fn scale(self, s: f32) -> Vec3 {
        Vec3 { x: self.x * s, y: self.y * s, z: self.z * s }
    }

    pub fn dot(self, b: Vec3) -> f32 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }

    pub fn cross(self, b: Vec3) -> Vec3 {
        Vec3 { x: self.y * b.z - self.z * b.y, y: self.z * b.x - self.x * b.z, z: self.x * b.y - self.y * b.x }
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn normalize(self) -> Vec3 {
        let l = self.length();
        if l == 0.0 {
            return self;
        }
        self.scale(1.0 / l)
    }
}

/// Column-major 4x4: m[c*4 + r] is (row r, column c), the WGSL layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    pub m: [f32; 16],
}

impl Mat4 {
    pub fn zero() -> Mat4 {
        Mat4 { m: [0.0; 16] }
    }

    pub fn identity() -> Mat4 {
        let mut r = Mat4::zero();
        r.m[0] = 1.0;
        r.m[5] = 1.0;
        r.m[10] = 1.0;
        r.m[15] = 1.0;
        r
    }

    pub fn at(self, row: usize, col: usize) -> f32 {
        self.m[col * 4 + row]
    }

    pub fn translation(t: Vec3) -> Mat4 {
        let mut r = Mat4::identity();
        r.m[12] = t.x;
        r.m[13] = t.y;
        r.m[14] = t.z;
        r
    }

    pub fn scaling(s: Vec3) -> Mat4 {
        let mut r = Mat4::zero();
        r.m[0] = s.x;
        r.m[5] = s.y;
        r.m[10] = s.z;
        r.m[15] = 1.0;
        r
    }

    /// C = A * B (apply B first, then A).
    pub fn mul(self, b: Mat4) -> Mat4 {
        let mut r = Mat4::zero();
        for col in 0..4 {
            for row in 0..4 {
                let mut sum: f32 = 0.0;
                for k in 0..4 {
                    sum += self.m[k * 4 + row] * b.m[col * 4 + k];
                }
                r.m[col * 4 + row] = sum;
            }
        }
        r
    }

    /// Transform a POINT (w = 1), perspective divide NOT applied.
    pub fn mul_point(self, v: Vec3) -> Vec3 {
        let a = &self.m;
        Vec3 {
            x: a[0] * v.x + a[4] * v.y + a[8] * v.z + a[12],
            y: a[1] * v.x + a[5] * v.y + a[9] * v.z + a[13],
            z: a[2] * v.x + a[6] * v.y + a[10] * v.z + a[14],
        }
    }

    /// Transform a POINT and return the full homogeneous 4-vector (w carries the divide).
    pub fn mul_point4(self, v: Vec3) -> [f32; 4] {
        let a = &self.m;
        [
            a[0] * v.x + a[4] * v.y + a[8] * v.z + a[12],
            a[1] * v.x + a[5] * v.y + a[9] * v.z + a[13],
            a[2] * v.x + a[6] * v.y + a[10] * v.z + a[14],
            a[3] * v.x + a[7] * v.y + a[11] * v.z + a[15],
        ]
    }

    /// Transform a DIRECTION (w = 0): translation does not apply.
    pub fn mul_dir(self, v: Vec3) -> Vec3 {
        let a = &self.m;
        Vec3 {
            x: a[0] * v.x + a[4] * v.y + a[8] * v.z,
            y: a[1] * v.x + a[5] * v.y + a[9] * v.z,
            z: a[2] * v.x + a[6] * v.y + a[10] * v.z,
        }
    }

    pub fn transpose(self) -> Mat4 {
        let mut r = Mat4::zero();
        for col in 0..4 {
            for row in 0..4 {
                r.m[row * 4 + col] = self.m[col * 4 + row];
            }
        }
        r
    }

    /// Right-handed view matrix: the eye maps to the origin, and the camera looks down -Z in the space it produces.
    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
        let zaxis = eye.sub(target).normalize(); // backward
        let xaxis = up.cross(zaxis).normalize(); // right
        let yaxis = zaxis.cross(xaxis); // true up
        let mut r = Mat4::zero();
        r.m[0] = xaxis.x;
        r.m[4] = xaxis.y;
        r.m[8] = xaxis.z;
        r.m[1] = yaxis.x;
        r.m[5] = yaxis.y;
        r.m[9] = yaxis.z;
        r.m[2] = zaxis.x;
        r.m[6] = zaxis.y;
        r.m[10] = zaxis.z;
        r.m[12] = -xaxis.dot(eye);
        r.m[13] = -yaxis.dot(eye);
        r.m[14] = -zaxis.dot(eye);
        r.m[15] = 1.0;
        r
    }

    /// Right-handed perspective with WebGPU's [0, 1] clip depth.
    pub fn perspective(fovy_rad: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        let f = 1.0 / (fovy_rad * 0.5).ztan();
        let mut r = Mat4::zero();
        r.m[0] = f / aspect;
        r.m[5] = f;
        r.m[10] = far / (near - far);
        r.m[11] = -1.0;
        r.m[14] = (far * near) / (near - far);
        r
    }

    /// Right-handed orthographic with WebGPU's [0, 1] clip depth.
    pub fn ortho(l: f32, rgt: f32, bot: f32, top: f32, near: f32, far: f32) -> Mat4 {
        let mut r = Mat4::identity();
        r.m[0] = 2.0 / (rgt - l);
        r.m[5] = 2.0 / (top - bot);
        r.m[10] = 1.0 / (near - far);
        r.m[12] = -(rgt + l) / (rgt - l);
        r.m[13] = -(top + bot) / (top - bot);
        r.m[14] = near / (near - far);
        r
    }

    /// The NORMAL matrix: the inverse transpose of the upper-left 3x3, so normals survive non-uniform scale; the
    /// identity when the 3x3 is singular.
    pub fn normal_matrix(self) -> Mat4 {
        let a = &self.m;
        let (a00, a01, a02) = (a[0], a[4], a[8]);
        let (a10, a11, a12) = (a[1], a[5], a[9]);
        let (a20, a21, a22) = (a[2], a[6], a[10]);

        let c00 = a11 * a22 - a12 * a21;
        let c01 = a12 * a20 - a10 * a22;
        let c02 = a10 * a21 - a11 * a20;
        let det = a00 * c00 + a01 * c01 + a02 * c02;
        if det.abs() < 1e-20 {
            return Mat4::identity();
        }
        let inv_det = 1.0 / det;

        // inverse = adj/det; we want (inverse)^T, so the cofactors go straight into the transposed slots
        let mut r = Mat4::zero();
        r.m[0] = c00 * inv_det;
        r.m[4] = c01 * inv_det;
        r.m[8] = c02 * inv_det;
        r.m[1] = (a02 * a21 - a01 * a22) * inv_det;
        r.m[5] = (a00 * a22 - a02 * a20) * inv_det;
        r.m[9] = (a01 * a20 - a00 * a21) * inv_det;
        r.m[2] = (a01 * a12 - a02 * a11) * inv_det;
        r.m[6] = (a02 * a10 - a00 * a12) * inv_det;
        r.m[10] = (a00 * a11 - a01 * a10) * inv_det;
        r.m[15] = 1.0;
        r
    }
}

/// Unit quaternion rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Quat {
        Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }
    }
}

impl Quat {
    pub fn identity() -> Quat {
        Quat::default()
    }

    pub fn from_axis_angle(axis: Vec3, angle_rad: f32) -> Quat {
        let n = axis.normalize();
        let h = angle_rad * 0.5;
        let s = h.zsin();
        Quat { x: n.x * s, y: n.y * s, z: n.z * s, w: h.zcos() }
    }

    /// a * b = "apply b, then a", matching matrix composition order.
    pub fn mul(self, b: Quat) -> Quat {
        let a = self;
        Quat {
            x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
            z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
            w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
        }
    }

    pub fn normalize(self) -> Quat {
        let q = self;
        let l = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
        if l == 0.0 {
            return Quat::identity();
        }
        Quat { x: q.x / l, y: q.y / l, z: q.z / l, w: q.w / l }
    }

    pub fn to_mat4(self) -> Mat4 {
        let q = self.normalize();
        let xx = q.x * q.x;
        let yy = q.y * q.y;
        let zz = q.z * q.z;
        let xy = q.x * q.y;
        let xz = q.x * q.z;
        let yz = q.y * q.z;
        let wx = q.w * q.x;
        let wy = q.w * q.y;
        let wz = q.w * q.z;
        let mut r = Mat4::identity();
        r.m[0] = 1.0 - 2.0 * (yy + zz);
        r.m[1] = 2.0 * (xy + wz);
        r.m[2] = 2.0 * (xz - wy);
        r.m[4] = 2.0 * (xy - wz);
        r.m[5] = 1.0 - 2.0 * (xx + zz);
        r.m[6] = 2.0 * (yz + wx);
        r.m[8] = 2.0 * (xz + wy);
        r.m[9] = 2.0 * (yz - wx);
        r.m[10] = 1.0 - 2.0 * (xx + yy);
        r
    }
}

/// Position + rotation + scale, kept as data; `to_mat4` is the only place it meets the matrices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Transform {
        Transform { position: Vec3::default(), rotation: Quat::default(), scale: Vec3 { x: 1.0, y: 1.0, z: 1.0 } }
    }
}

impl Transform {
    /// Scale, then rotate, then translate.
    pub fn to_mat4(self) -> Mat4 {
        let s = Mat4::scaling(self.scale);
        let r = self.rotation.to_mat4();
        let t = Mat4::translation(self.position);
        t.mul(r.mul(s))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fovy_rad: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Camera {
        Camera {
            eye: Vec3 { x: 0.0, y: 0.0, z: 5.0 },
            target: Vec3::default(),
            up: Vec3 { x: 0.0, y: 1.0, z: 0.0 },
            fovy_rad: std::f32::consts::PI / 4.0,
            near: 0.1,
            far: 100.0,
        }
    }
}

impl Camera {
    pub fn view(self) -> Mat4 {
        Mat4::look_at(self.eye, self.target, self.up)
    }

    pub fn projection(self, aspect: f32) -> Mat4 {
        Mat4::perspective(self.fovy_rad, aspect, self.near, self.far)
    }

    pub fn view_projection(self, aspect: f32) -> Mat4 {
        self.projection(aspect).mul(self.view())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, tol: f32) {
        assert!((a - b).abs() <= tol, "{a} vs {b}");
    }

    #[test]
    fn identity_is_the_multiplicative_identity() {
        let t = Mat4::translation(Vec3::new(3.0, -4.0, 5.0))
            .mul(Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0), 0.7).to_mat4());
        let r = t.mul(Mat4::identity());
        for (x, y) in t.m.iter().zip(r.m.iter()) {
            near(*x, *y, 1e-6);
        }
    }

    #[test]
    fn look_at_sends_the_eye_to_the_origin() {
        let eye = Vec3::new(4.0, 3.0, 10.0);
        let target = Vec3::new(-1.0, 2.0, 0.0);
        let v = Mat4::look_at(eye, target, Vec3::new(0.0, 1.0, 0.0));
        let o = v.mul_point(eye);
        near(o.x, 0.0, 1e-4);
        near(o.y, 0.0, 1e-4);
        near(o.z, 0.0, 1e-4);
        let t = v.mul_point(target);
        near(t.x, 0.0, 1e-4);
        near(t.y, 0.0, 1e-4);
        assert!(t.z < 0.0);
        near(t.z, -target.sub(eye).length(), 1e-3);
    }

    #[test]
    fn look_at_the_worked_values() {
        let v = Mat4::look_at(Vec3::new(4.0, 3.0, 10.0), Vec3::new(-1.0, 2.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let want: [f64; 16] = [
            0.8944272398948669,
            -0.03984095901250839,
            0.44543540477752686,
            0.0,
            0.0,
            0.9960238933563232,
            0.08908708393573761,
            0.0,
            -0.44721361994743347,
            -0.07968191802501678,
            0.8908708095550537,
            0.0,
            0.8944270610809326,
            -2.031888723373413,
            -10.957711219787598,
            1.0,
        ];
        for (got, w) in v.m.iter().zip(want.iter()) {
            assert_eq!(f64::from(*got), *w);
        }
    }

    #[test]
    fn perspective_maps_near_to_0_and_far_to_1() {
        let (n, f) = (0.5f32, 40.0f32);
        let p = Mat4::perspective(std::f32::consts::PI / 3.0, 16.0 / 9.0, n, f);
        let at_near = p.mul_point4(Vec3::new(0.0, 0.0, -n));
        near(at_near[2] / at_near[3], 0.0, 1e-5);
        let at_far = p.mul_point4(Vec3::new(0.0, 0.0, -f));
        near(at_far[2] / at_far[3], 1.0, 1e-5);
        near(at_far[3], f, 1e-3);
    }

    #[test]
    fn quaternion_composition_equals_matrix_composition() {
        let a = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), 0.9);
        let b = Quat::from_axis_angle(Vec3::new(1.0, 0.3, 0.2), -0.4);
        let by_quat = a.mul(b).to_mat4();
        let by_mat = a.to_mat4().mul(b.to_mat4());
        for (x, y) in by_quat.m.iter().zip(by_mat.m.iter()) {
            near(*x, *y, 1e-5);
        }
    }

    #[test]
    fn the_normal_matrix_keeps_normals_perpendicular() {
        let model = Mat4::scaling(Vec3::new(4.0, 1.0, 1.0));
        let nrm = model.normal_matrix();
        let t2 = model.mul_dir(Vec3::new(1.0, 1.0, 0.0));
        let n2 = nrm.mul_dir(Vec3::new(1.0, -1.0, 0.0)).normalize();
        near(n2.dot(t2.normalize()), 0.0, 1e-5);
    }

    #[test]
    fn transform_scales_then_rotates_then_translates() {
        let tr = Transform {
            position: Vec3::new(5.0, 0.0, 0.0),
            scale: Vec3::new(2.0, 2.0, 2.0),
            rotation: Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), std::f32::consts::PI / 2.0),
        };
        let p = tr.to_mat4().mul_point(Vec3::new(1.0, 0.0, 0.0));
        near(p.x, 5.0, 1e-4);
        near(p.y, 2.0, 1e-4);
        near(p.z, 0.0, 1e-4);
    }
}

//! Where the camera stands for each view of the device.

use glam::camera::rh::{proj::directx, view::look_at_mat4};
use glam::{Mat4, Quat, Vec2, Vec3};

const FOV: f32 = 22.0;
const TILT: f32 = 12.0;
const MARGIN: f32 = 1.16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// From above, where it is played.
    Top,
    /// Close over the screen.
    Screen,
    /// Down at the settings on the front wall.
    Front,
    /// Down at the connections on the back wall.
    Back,
    /// Standing back from the device held in the hand.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
}

impl Pose {
    /// For a device of this size, standing in the middle of the table.
    pub fn of(view: View, size: Vec3, screen: (Vec3, Vec3), aspect: f32) -> Self {
        // Straight on at a wall, standing back far enough for its whole width.
        let wall = |side: f32| {
            let reach =
                (size.x * MARGIN / aspect / (2.0 * (FOV.to_radians() / 2.0).tan())).max(0.42);
            Self {
                eye: Vec3::new(0.0, reach * 0.36, side * (size.z / 2.0 + reach)),
                target: Vec3::new(0.0, 0.0085, side * size.z / 4.0),
                up: Vec3::Y,
            }
        };
        match view {
            View::Top => over(Vec3::ZERO, size, MARGIN, aspect),
            View::Screen => {
                let (min, max) = screen;
                over((min + max) / 2.0, max - min, 1.12, aspect)
            }
            View::Front => wall(1.0),
            View::Back => wall(-1.0),
            View::Hold => Self::held(Vec3::new(0.0, size.y / 2.0, 0.0), size, aspect),
        }
    }

    /// Straight at something on a wall, a little from above, close enough to fill the window:
    /// `side` 1 for the front wall, -1 for the back.
    pub fn facing(min: Vec3, max: Vec3, aspect: f32, side: f32) -> Self {
        let size = max - min;
        let need = (size.x / aspect).max(size.y * 3.0) * 1.14;
        let distance = need / (2.0 * (FOV.to_radians() / 2.0).tan());
        let centre = (min + max) / 2.0;
        let rise = 22f32.to_radians();
        Self {
            eye: centre + Vec3::new(0.0, rise.sin(), side * rise.cos()) * distance,
            target: centre,
            up: Vec3::Y,
        }
    }

    /// Above the front of something held up, far enough off to see it whichever way round it is.
    pub fn held(centre: Vec3, size: Vec3, aspect: f32) -> Self {
        let rise = 24f32.to_radians();
        let reach = size.length() * 0.84 * aspect.recip().max(1.0);
        let distance = reach / (2.0 * (FOV.to_radians() / 2.0).tan());
        Self {
            eye: centre + Vec3::new(0.0, rise.sin(), rise.cos()) * distance,
            target: centre,
            up: Vec3::Y,
        }
    }

    pub fn mix(self, to: Self, share: f32) -> Self {
        Self {
            eye: self.eye.lerp(to.eye, share),
            target: self.target.lerp(to.target, share),
            up: self.up.lerp(to.up, share).normalize_or(Vec3::Y),
        }
    }

    /// The whole camera swung round a point, `right` and `up` in radians, as a head moves
    /// round what it looks at: that point stays exactly where it shows, what stands nearer
    /// slides one way and what lies deeper the other.
    pub fn swung(self, pivot: Vec3, right: f32, up: f32) -> Self {
        let ahead = (self.target - self.eye).normalize();
        let side = ahead.cross(self.up).normalize();
        let turn =
            Quat::from_axis_angle(side.cross(ahead), right) * Quat::from_axis_angle(side, -up);
        Self {
            eye: pivot + turn * (self.eye - pivot),
            target: pivot + turn * (self.target - pivot),
            up: turn * self.up,
        }
    }

    /// The ray through a point of the picture (-1 to 1 right and up): where it starts and
    /// which way it goes.
    pub fn ray(&self, aspect: f32, point: Vec2) -> (Vec3, Vec3) {
        let back = self.matrix(aspect).inverse();
        let place = |depth| back.project_point3(point.extend(depth));
        (place(0.0), (place(1.0) - place(0.0)).normalize())
    }

    pub fn matrix(&self, aspect: f32) -> Mat4 {
        directx::perspective(FOV.to_radians(), aspect, 0.02, 20.0)
            * look_at_mat4(self.eye, self.target, self.up)
    }
}

/// Over something, tilted a little, with all of it in view.
fn over(centre: Vec3, size: Vec3, margin: f32, aspect: f32) -> Pose {
    let tilt = TILT.to_radians();
    let need = (size.z * tilt.cos()).max(size.x / aspect) * margin;
    let distance = need / (2.0 * (FOV.to_radians() / 2.0).tan());
    Pose {
        eye: centre + Vec3::new(0.0, tilt.cos(), tilt.sin()) * distance,
        target: centre,
        up: Vec3::NEG_Z,
    }
}

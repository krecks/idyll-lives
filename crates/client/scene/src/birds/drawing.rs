//! A bird drawn: its parts' matrices written into the species' buffers.

use super::*;

impl<V: BirdView, A: BirdAssets> Birds<V, A> {
    /// Writes a bird's matrices into its species' buffers: the parts whose pose changed since they were last written
    /// (all of them if it moved, the wings only while spread). Whether it wrote any.
    pub(super) fn write(&mut self, b: &mut Bird) -> bool {
        let Some(si) = b.look else { return false };
        let Some(look) = self.looks[si].as_mut() else {
            return false;
        };
        if b.slot >= look.capacity {
            return false;
        }
        let w = &mut b.drawn;
        let moved = changed(w[pose::X], b.x, STILL_M)
            || changed(w[pose::Y], b.y, STILL_M)
            || changed(w[pose::Z], b.z, STILL_M)
            || changed(w[pose::YAW], b.yaw, STILL_RAD)
            || changed(w[pose::PITCH], b.pitch, STILL_RAD)
            || changed(w[pose::ROLL], b.roll, STILL_RAD);
        let mut parts = if moved { ALL_PARTS } else { 0 };
        if !moved {
            if changed(w[pose::PUFF], b.puff, STILL_SCALE) {
                parts |= 1 << BODY;
            }
            if changed(w[pose::HY], b.hy, STILL_RAD)
                || changed(w[pose::HP], b.hp, STILL_RAD)
                || changed(w[pose::HR], b.hr, STILL_RAD)
                || changed(w[pose::BOB], b.bob, STILL_M)
            {
                parts |= 1 << HEAD;
            }
            if changed(w[pose::TAIL], b.tail, STILL_RAD) {
                parts |= 1 << TAIL;
            }
        }
        // Shut wings are hidden (scaled to nothing): written as they shut, open, or beat.
        let wings = changed(w[pose::SPREAD], b.spread, STILL_SCALE)
            || (b.spread > 0.0 && (moved || changed(w[pose::FLAP], b.flap, STILL_RAD)));
        if wings {
            parts |= (1 << WING_L) | (1 << WING_R);
        } else {
            parts &= !((1 << WING_L) | (1 << WING_R));
        }
        if parts == 0 {
            return false;
        }
        let o = b.slot * 16;
        let s = b.size;
        // Placed by the body's middle (it pitches and rolls about that), feet down.
        let q_turn = quat_yaw_pitch_roll(b.yaw, b.pitch, b.roll);
        let mut m_world = [0.0; 16];
        compose(
            s,
            s,
            s,
            &q_turn,
            b.x,
            b.y + look.centre * s,
            b.z,
            &mut m_world,
        );
        r32(&mut m_world);
        let mut m_pose = [0.0; 16];
        translation(0.0, -look.centre, 0.0, &mut m_pose);
        r32(&mut m_pose);
        let mut m_base = [0.0; 16];
        multiply(&m_pose, &m_world, &mut m_base);
        r32(&mut m_base);
        if parts & (1 << BODY) != 0 {
            // Puffed up about its middle.
            scaling(b.puff, b.puff, b.puff, &mut m_pose);
            r32(&mut m_pose);
            about(&mut m_pose, [0.0, look.centre, 0.0], 0.0);
            put(&m_pose, &m_base, &mut look.buffers[BODY], o);
            w[pose::PUFF] = b.puff as f32;
        }
        if parts & (1 << HEAD) != 0 {
            // Yaw, pitch and a cock of it about the neck, and a dove's bob.
            rotation_yaw_pitch_roll(b.hy, b.hp, b.hr, &mut m_pose);
            about(&mut m_pose, look.pivots[HEAD], b.bob);
            put(&m_pose, &m_base, &mut look.buffers[HEAD], o);
            w[pose::HY] = b.hy as f32;
            w[pose::HP] = b.hp as f32;
            w[pose::HR] = b.hr as f32;
            w[pose::BOB] = b.bob as f32;
        }
        if parts & (1 << TAIL) != 0 {
            // Up and down about its base.
            rotation_x(b.tail, &mut m_pose);
            r32(&mut m_pose);
            about(&mut m_pose, look.pivots[TAIL], 0.0);
            put(&m_pose, &m_base, &mut look.buffers[TAIL], o);
            w[pose::TAIL] = b.tail as f32;
        }
        if wings {
            // Beating about the shoulders (up: the tips rise), hidden while shut.
            for part in WING_L..=WING_R {
                let mut m_turn = [0.0; 16];
                scaling(b.spread, b.spread, b.spread, &mut m_pose);
                r32(&mut m_pose);
                rotation_z(if part == WING_L { -b.flap } else { b.flap }, &mut m_turn);
                r32(&mut m_turn);
                let scaled = m_pose;
                multiply(&scaled, &m_turn, &mut m_pose);
                r32(&mut m_pose);
                about(&mut m_pose, look.pivots[part], 0.0);
                put(&m_pose, &m_base, &mut look.buffers[part], o);
            }
            w[pose::SPREAD] = b.spread as f32;
            w[pose::FLAP] = b.flap as f32;
        }
        if moved {
            w[pose::X] = b.x as f32;
            w[pose::Y] = b.y as f32;
            w[pose::Z] = b.z as f32;
            w[pose::YAW] = b.yaw as f32;
            w[pose::PITCH] = b.pitch as f32;
            w[pose::ROLL] = b.roll as f32;
        }
        look.dirty |= parts;
        true
    }

    /// Gives a species' parts room for `count` birds (each written whole when it's next placed).
    pub(super) fn size(&mut self, si: usize, count: usize) {
        let Some(look) = self.looks[si].as_mut() else {
            return;
        };
        look.count = count;
        if count > look.capacity || count == 0 {
            look.capacity = count.max(1);
            look.buffers = (0..PARTS).map(|_| vec![0.0; look.capacity * 16]).collect();
        }
        self.view.set_buffers(SPECIES[si].id, look, self.visible);
        for b in self.birds.iter_mut() {
            if b.look == Some(si) {
                b.drawn.fill(f32::NAN);
            }
        }
    }
}

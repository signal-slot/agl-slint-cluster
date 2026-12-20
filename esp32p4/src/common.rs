// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

//! What every board's `main.rs` has in common: the Slint platform, the
//! rendering of one layer, and `apply()`. Each of them includes this file; the
//! `AppWindow` it speaks of is the one that crate compiled from `ui/`.

use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{MinimalSoftwareWindow, SoftwareRenderer};
use slint::platform::{Platform, WindowAdapter};
use slint::ComponentHandle;

use crate::telemetry::{Beam, Cruise, Lane, Telemetry, Warn};
use crate::{AppWindow, RenderPass};

/// Render the whole window once with only `pass` of the UI visible.
pub fn render_layer(
    ui: &AppWindow,
    window: &MinimalSoftwareWindow,
    pass: i32,
    render: impl FnOnce(&SoftwareRenderer),
) {
    ui.global::<RenderPass>().set_pass(pass);
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    let mut render = Some(render);
    window.draw_if_needed(|renderer| (render.take().expect("one draw"))(renderer));
    assert!(render.is_none(), "the layer was not drawn");
}

/// The Slint platform: one full-screen window, time from the system clock. The
/// event loop is the one in `main`.
pub struct Board {
    pub window: Rc<MinimalSoftwareWindow>,
    pub start: Instant,
}

impl Platform for Board {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }

    fn debug_log(&self, arguments: core::fmt::Arguments) {
        println!("{arguments}");
    }
}

/// Push one telemetry frame into the UI: the same mapping as `apply` in
/// `rust/src/main.rs`, except for the clock and the level bars.
pub fn apply(ui: &AppWindow, t: &Telemetry, blink: bool, uptime: Duration) {
    ui.set_speed(t.speed_kmh);
    ui.set_charge_angle((-6.0 + t.power * 118.0).clamp(-138.0, 138.0));
    ui.set_efficiency_percent(t.efficiency_percent);
    ui.set_avg_efficiency(format!("{:.1}", t.avg_efficiency_kwh).into());
    ui.set_range_km(format!("{}", t.range_km as u32).into());
    // The two level bars are at most some 200 pixels long. Passing the levels on
    // unrounded would repaint them on every frame for changes far too small
    // to see, and a frame's cost here is what it repaints.
    ui.set_battery_level((t.battery_level * 200.0).round() / 200.0);
    ui.set_fuel_level((t.fuel_level * 200.0).round() / 200.0);
    ui.set_outside_temp(format!("{}", t.outside_temp_c).into());
    ui.set_odo(group_thousands(t.odo_km as u32).into());
    ui.set_drive_time(format!("{:02}:{:02}", t.trip_seconds / 60, t.trip_seconds % 60).into());
    ui.set_turn_distance(format!("{:.1}", t.turn_distance_km).into());
    ui.set_turn_street(t.turn_street.clone().into());
    ui.set_cruise_speed(format!("{}", t.cruise_speed_kmh as u32).into());
    ui.set_lta_on(t.lta_on);
    ui.set_lca_on(t.lca_on);
    ui.set_gear(t.gear.to_string().into());
    ui.set_ready(t.ready);

    ui.set_turn_left_on(t.turn_left && blink);
    ui.set_turn_right_on(t.turn_right && blink);
    ui.set_tt_lights(match t.headlights {
        Beam::Off => 0,
        Beam::Low => 1,
        Beam::High => 2,
    });
    ui.set_tt_engine(warn_level(t.engine));
    ui.set_tt_oil(warn_level(t.oil));
    ui.set_tt_battery(warn_level(t.battery_warn));
    ui.set_tt_abs(warn_level(t.abs));
    ui.set_tt_parking_brake(t.parking_brake as i32);
    ui.set_tt_seatbelt(t.seatbelt as i32);
    ui.set_tt_door(t.door_open as i32);
    ui.set_tt_cruise(match t.cruise {
        Cruise::Off => 0,
        Cruise::Set => 1,
        Cruise::Active => 2,
    });
    ui.set_tt_lane(match t.lane {
        Lane::Off => 0,
        Lane::Tracking => 1,
        Lane::Warn => 2,
        Lane::Depart => 3,
    });

    // The board has no battery-backed clock and this demo no network, so the
    // clock starts at the design's 12:34 and runs from there.
    let minutes = 12 * 60 + 34 + uptime.as_secs() / 60;
    ui.set_time(format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60).into());
}

fn warn_level(w: Warn) -> i32 {
    match w {
        Warn::Off => 0,
        Warn::Amber => 1,
        Warn::Red => 2,
    }
}

fn group_thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

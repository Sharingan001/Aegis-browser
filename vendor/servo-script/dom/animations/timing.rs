/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 104: where an animation is at a given time (D-102). Only numbers, all times are in
//! milliseconds.
//!
//! <https://drafts.csswg.org/web-animations-1/#timing-model>

use script_bindings::codegen::GenericBindings::AnimationEffectBinding::{
    FillMode, PlaybackDirection,
};
use style::values::computed::TimingFunction;
use style::values::generics::easing::BeforeFlag;

/// How exact curves are.
const EPSILON: f64 = 1e-5;

/// What an effect was told about its times.
pub(crate) struct Timing {
    pub(crate) delay: f64,
    pub(crate) end_delay: f64,
    pub(crate) fill: FillMode,
    pub(crate) iteration_start: f64,
    /// May be infinite.
    pub(crate) iterations: f64,
    /// Of one iteration. May be infinite.
    pub(crate) duration: f64,
    pub(crate) direction: PlaybackDirection,
    pub(crate) easing: TimingFunction,
}

/// <https://drafts.csswg.org/web-animations-1/#animation-effect-phases-and-states>
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Phase {
    /// There is no time.
    Idle,
    Before,
    Active,
    After,
}

/// Where an effect is at one time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment {
    pub(crate) phase: Phase,
    /// None while the effect changes nothing.
    pub(crate) progress: Option<f64>,
    pub(crate) iteration: Option<f64>,
}

impl Timing {
    /// <https://drafts.csswg.org/web-animations-1/#active-duration>
    pub(crate) fn active_duration(&self) -> f64 {
        // Zero times infinity is no number.
        if self.duration == 0. || self.iterations == 0. {
            return 0.;
        }
        self.duration * self.iterations
    }

    /// <https://drafts.csswg.org/web-animations-1/#end-time>
    pub(crate) fn end_time(&self) -> f64 {
        (self.delay + self.active_duration() + self.end_delay).max(0.)
    }

    fn phase(&self, time: f64, backwards: bool) -> Phase {
        let end = self.end_time();
        let before_active = self.delay.min(end).max(0.);
        let active_after = (self.delay + self.active_duration()).min(end).max(0.);
        if time < before_active || (backwards && time == before_active) {
            Phase::Before
        } else if time > active_after || (!backwards && time == active_after) {
            Phase::After
        } else {
            Phase::Active
        }
    }

    /// Where the effect is at `time`. `backwards` says whether the animation plays backwards.
    pub(crate) fn at(&self, time: Option<f64>, backwards: bool) -> Moment {
        let nothing = |phase| Moment {
            phase,
            progress: None,
            iteration: None,
        };
        let Some(time) = time else {
            return nothing(Phase::Idle);
        };
        let phase = self.phase(time, backwards);
        let active_duration = self.active_duration();

        // https://drafts.csswg.org/web-animations-1/#calculating-the-active-time
        let active_time = match (phase, self.fill) {
            (Phase::Active, _) => time - self.delay,
            (Phase::Before, FillMode::Backwards | FillMode::Both) => (time - self.delay).max(0.),
            (Phase::After, FillMode::Forwards | FillMode::Both) => {
                (time - self.delay).min(active_duration).max(0.)
            },
            _ => return nothing(phase),
        };

        // https://drafts.csswg.org/web-animations-1/#calculating-the-overall-progress
        let overall = self.iteration_start +
            if self.duration != 0. {
                active_time / self.duration
            } else if phase == Phase::Before {
                0.
            } else {
                self.iterations
            };

        // https://drafts.csswg.org/web-animations-1/#calculating-the-simple-iteration-progress
        let mut simple = if overall.is_infinite() {
            self.iteration_start % 1.
        } else {
            overall % 1.
        };
        if simple == 0. &&
            matches!(phase, Phase::Active | Phase::After) &&
            active_time == active_duration &&
            self.iterations != 0.
        {
            simple = 1.;
        }

        // https://drafts.csswg.org/web-animations-1/#calculating-the-current-iteration
        let iteration = if phase == Phase::After && self.iterations.is_infinite() {
            f64::INFINITY
        } else if simple == 1. {
            overall.floor() - 1.
        } else {
            overall.floor()
        };

        // https://drafts.csswg.org/web-animations-1/#calculating-the-directed-progress
        let is_odd = iteration % 2. == 1.;
        let reversed = match self.direction {
            PlaybackDirection::Normal => false,
            PlaybackDirection::Reverse => true,
            PlaybackDirection::Alternate => is_odd,
            PlaybackDirection::Alternate_reverse => !is_odd,
        };
        let directed = if reversed { 1. - simple } else { simple };

        // https://drafts.csswg.org/web-animations-1/#calculating-the-transformed-progress
        let before = match phase {
            Phase::Before => !reversed,
            Phase::After => reversed,
            _ => false,
        };
        let before = if before {
            BeforeFlag::Set
        } else {
            BeforeFlag::Unset
        };
        Moment {
            phase,
            progress: Some(self.easing.calculate_output(directed, before, EPSILON)),
            iteration: Some(iteration),
        }
    }
}

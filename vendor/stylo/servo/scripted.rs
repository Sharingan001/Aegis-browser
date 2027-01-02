/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 104: what animations by scripts (`Element.animate`) look like (D-102).
//!
//! When such an animation is where is decided by the script thread, which has play, pause, seek and
//! the rest. It leaves here one number for each animation and picture, the progress, and this turns
//! it into values of properties. So these animations know no time.

use super::animation::{ElementAnimationSet, IntermediateComputedKeyframe};
use crate::context::SharedStyleContext;
use crate::derives::*;
use crate::dom::TElement;
use crate::properties::animated_properties::{AnimationValue, AnimationValueMap};
use crate::properties::longhands::animation_composition::computed_value::single_value::T as AnimationComposition;
use crate::properties::{
    ComputedValues, Importance, PropertyDeclarationBlock, PropertyDeclarationId,
};
use crate::style_resolver::StyleResolverForElement;
use crate::values::animated::{Animate, Procedure};
use crate::values::computed::TimingFunction;
use crate::values::generics::easing::BeforeFlag;
use euclid::default::Size2D;
use servo_arc::Arc;

/// How exact the curves between two keyframes are.
const EPSILON: f64 = 1e-5;

/// One keyframe as the script wrote it, with its place already known.
#[derive(Clone, Debug, MallocSizeOf)]
pub struct ScriptedKeyframe {
    /// From 0 to 1. The keyframes of an animation are sorted by it.
    pub offset: f64,
    /// How to go from here to the next one.
    pub timing_function: TimingFunction,
    /// Whether the values replace what is below them or add to it.
    pub composition: AnimationComposition,
    /// What the script asked for.
    pub declarations: PropertyDeclarationBlock,
}

/// A value of one property at one place.
#[derive(Clone, Debug, MallocSizeOf)]
struct Point {
    offset: f64,
    timing_function: TimingFunction,
    composition: AnimationComposition,
    value: AnimationValue,
}

/// The way of one property through all keyframes.
#[derive(Clone, Debug, MallocSizeOf)]
struct Track {
    /// What the property has without animations by scripts.
    base: AnimationValue,
    /// Never empty.
    points: Vec<Point>,
}

/// An animation by a script, as far as styles need to know it.
#[derive(Clone, Debug, MallocSizeOf)]
pub struct ScriptedAnimation {
    /// Names the animation. Later ones have larger numbers and go over the earlier ones.
    pub id: u64,
    /// What it does.
    pub keyframes: Vec<ScriptedKeyframe>,
    /// How far it is, after all curves, so it may be below 0 or above 1. None while it has no
    /// effect.
    pub progress: Option<f64>,
    /// Empty until the style of the element was worked out once with it.
    tracks: Option<Vec<Track>>,
}

/// What values in keyframes depend on, beside the style of the element itself.
#[derive(Clone, Debug)]
pub struct Surroundings {
    parent: Option<Arc<ComputedValues>>,
    viewport: Size2D<f32>,
}

impl Surroundings {
    /// Those of the given element.
    pub fn of<E: TElement>(element: E, context: &SharedStyleContext) -> Self {
        Self {
            parent: element
                .inheritance_parent()
                .and_then(|parent| Some(parent.borrow_data()?.styles.get_primary()?.clone())),
            viewport: context.stylist.device().viewport_size().to_untyped(),
        }
    }

    /// Whether these are the same, and not only equal, so that it costs nothing to ask.
    pub fn is(&self, other: &Self) -> bool {
        self.viewport == other.viewport
            && match (&self.parent, &other.parent) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// Whether relative sizes, variables and the like mean the same in both styles.
fn means_the_same(a: &ComputedValues, b: &ComputedValues) -> bool {
    std::ptr::eq(a, b)
        || a.get_font() == b.get_font()
            && a.get_inherited_text().color == b.get_inherited_text().color
            && a.writing_mode == b.writing_mode
            && a.effective_zoom == b.effective_zoom
            && a.custom_properties() == b.custom_properties()
}

impl ScriptedAnimation {
    /// A new one, which changes nothing until it was worked out.
    pub fn new(id: u64, keyframes: Vec<ScriptedKeyframe>, progress: Option<f64>) -> Self {
        Self {
            id,
            keyframes,
            progress,
            tracks: None,
        }
    }

    /// Other keyframes, which have to be worked out first.
    pub fn set_keyframes(&mut self, keyframes: Vec<ScriptedKeyframe>) {
        self.keyframes = keyframes;
        self.tracks = None;
    }

    /// Whether the animation decides over this property now.
    fn changes(&self, property: PropertyDeclarationId) -> bool {
        self.progress.is_some()
            && self
                .tracks
                .iter()
                .flatten()
                .any(|track| track.base.id() == property)
    }

    /// Works out the values of the keyframes for an element with the style `base`.
    fn compute<E: TElement>(
        &mut self,
        element: E,
        context: &SharedStyleContext,
        base: &Arc<ComputedValues>,
        resolver: &mut StyleResolverForElement<E>,
    ) {
        let mut tracks: Vec<Track> = Vec::new();
        for keyframe in &self.keyframes {
            let mut declarations = PropertyDeclarationBlock::new();
            for declaration in keyframe.declarations.normal_declaration_iter() {
                declarations.push(
                    declaration.to_physical(base.writing_mode),
                    Importance::Normal,
                );
            }
            let properties = declarations.property_ids().clone();
            let style = IntermediateComputedKeyframe::with_declarations(declarations)
                .resolve_style(element, context, base, resolver);
            for property in properties.iter() {
                let Some(value) = AnimationValue::from_computed_values(property, &style) else {
                    continue;
                };
                let point = Point {
                    offset: keyframe.offset,
                    timing_function: keyframe.timing_function.clone(),
                    composition: keyframe.composition,
                    value,
                };
                if let Some(track) = tracks.iter_mut().find(|t| t.base.id() == property) {
                    track.points.push(point);
                } else if let Some(base) = AnimationValue::from_computed_values(property, base) {
                    tracks.push(Track {
                        base,
                        points: vec![point],
                    });
                }
            }
        }
        self.tracks = Some(tracks);
    }

    /// Puts its values over those that are already in the map.
    fn add_to(&self, map: &mut AnimationValueMap) {
        let Some(progress) = self.progress else {
            return;
        };
        for track in self.tracks.iter().flatten() {
            let property = track.base.id().to_owned();
            let value = track.value_at(progress, map.get(&property).unwrap_or(&track.base));
            map.insert(property, value);
        }
    }

    /// The properties it changes and their values, with `below` under it.
    pub fn values(&self, mut below: AnimationValueMap) -> Vec<AnimationValue> {
        self.add_to(&mut below);
        self.tracks
            .iter()
            .flatten()
            .filter_map(|track| below.remove(&track.base.id().to_owned()))
            .collect()
    }

    /// The properties it changes, also while it has no effect. None as long as nobody knows.
    pub fn properties(&self) -> Option<impl Iterator<Item = PropertyDeclarationId<'_>>> {
        Some(self.tracks.as_ref()?.iter().map(|track| track.base.id()))
    }
}

impl Point {
    /// <https://drafts.csswg.org/web-animations-1/#applying-the-composite-operation>
    fn over(&self, under: &AnimationValue) -> AnimationValue {
        let procedure = match self.composition {
            AnimationComposition::Replace => return self.value.clone(),
            AnimationComposition::Add => Procedure::Add,
            AnimationComposition::Accumulate => Procedure::Accumulate { count: 1 },
        };
        under
            .animate(&self.value, procedure)
            .unwrap_or_else(|()| self.value.clone())
    }
}

impl Track {
    /// <https://drafts.csswg.org/web-animations-1/#the-effect-value-of-a-keyframe-effect>
    ///
    /// Where the first or last keyframe does not name the property, `under` stands for it.
    fn value_at(&self, progress: f64, under: &AnimationValue) -> AnimationValue {
        let points = &self.points;
        let at = |offset: f64| points.iter().filter(move |p| p.offset == offset);
        // A jump at the very start or end. Whoever goes beyond it gets what is outside.
        if progress < 0. && at(0.).count() > 1 {
            return points[0].over(under);
        }
        if progress >= 1. && at(1.).count() > 1 {
            return points[points.len() - 1].over(under);
        }
        let start = points
            .iter()
            .rposition(|p| p.offset <= progress && p.offset < 1.)
            .or_else(|| points.iter().rposition(|p| p.offset == 0.));
        let from = start.map(|index| &points[index]);
        let to = points.get(start.map_or(0, |index| index + 1));

        let start = from.map_or(0., |p| p.offset);
        let length = to.map_or(1., |p| p.offset) - start;
        let mut distance = if length > 0. {
            (progress - start) / length
        } else {
            1.
        };
        if let Some(from) = from {
            distance =
                from.timing_function
                    .calculate_output(distance, BeforeFlag::Unset, EPSILON);
        }

        let value = |point: Option<&Point>| point.map_or_else(|| under.clone(), |p| p.over(under));
        // The values themselves, because one between them may be written in another way.
        if distance == 0. {
            return value(from);
        }
        if distance == 1. {
            return value(to);
        }
        let (from, to) = (value(from), value(to));
        from.animate(&to, Procedure::Interpolate { progress: distance })
            .unwrap_or(if distance < 0.5 { from } else { to })
    }
}

/// The animations by scripts of one element, and what is needed to know when their values change.
#[derive(Debug, Default, MallocSizeOf)]
pub struct ScriptedAnimations {
    /// Sorted by their numbers.
    pub all: Vec<ScriptedAnimation>,
    /// The style that the element would have without them. Transitions start from it: they are about
    /// what the page's styles say, and not about what an animation shows.
    #[ignore_malloc_size_of = "Arc is hard"]
    pub base: Option<Arc<ComputedValues>>,
    /// What else the keyframes were worked out with.
    #[ignore_malloc_size_of = "Arc is hard"]
    pub surroundings: Option<Surroundings>,
}

impl ScriptedAnimations {
    /// Whether any of them changes the style now.
    pub fn have_an_effect(&self) -> bool {
        self.all.iter().any(|animation| animation.progress.is_some())
    }

    /// Whether one of them decides over this property now. Then no transition does.
    pub fn change(&self, property: PropertyDeclarationId) -> bool {
        self.all.iter().any(|animation| animation.changes(property))
    }

    /// Puts all values over those that are already in the map.
    pub fn add_to(&self, map: &mut AnimationValueMap) {
        for animation in &self.all {
            animation.add_to(map);
        }
    }

    /// Adds an animation, or puts it in the place of the one with the same number.
    pub fn insert(&mut self, animation: ScriptedAnimation) {
        match self.all.binary_search_by_key(&animation.id, |a| a.id) {
            Ok(index) => self.all[index] = animation,
            Err(index) => self.all.insert(index, animation),
        }
    }

    /// The animation with this number.
    pub fn get_mut(&mut self, id: u64) -> Option<&mut ScriptedAnimation> {
        let index = self.all.binary_search_by_key(&id, |a| a.id).ok()?;
        Some(&mut self.all[index])
    }

    /// Takes an animation away. The style without animations stays until the next style.
    pub fn remove(&mut self, id: u64) -> Option<ScriptedAnimation> {
        let index = self.all.binary_search_by_key(&id, |a| a.id).ok()?;
        Some(self.all.remove(index))
    }

    /// The element is no longer there, so nothing that is known of its style counts.
    pub fn forget_styles(&mut self) {
        self.base = None;
        self.surroundings = None;
    }

    /// Takes over the style without animations, and works out again what depends on it. Returns
    /// whether that could have changed the style of the element.
    pub fn update<E: TElement>(
        &mut self,
        element: E,
        context: &SharedStyleContext,
        base: Arc<ComputedValues>,
        surroundings: Surroundings,
        resolver: &mut StyleResolverForElement<E>,
    ) -> bool {
        if self.all.is_empty() {
            self.forget_styles();
            return false;
        }
        let same_base = self.base.as_ref().is_some_and(|old| Arc::ptr_eq(old, &base));
        let same_meaning = self.surroundings.as_ref().is_some_and(|s| s.is(&surroundings))
            && self
                .base
                .as_ref()
                .is_some_and(|old| means_the_same(old, &base));
        let mut changed = false;
        for animation in &mut self.all {
            match &mut animation.tracks {
                Some(tracks) if same_meaning => {
                    if same_base {
                        continue;
                    }
                    for track in tracks {
                        let new = AnimationValue::from_computed_values(track.base.id(), &base);
                        if let Some(new) = new
                            && new != track.base
                        {
                            track.base = new;
                            changed = true;
                        }
                    }
                },
                _ => {
                    animation.compute(element, context, &base, resolver);
                    changed = true;
                },
            }
        }
        self.base = Some(base);
        self.surroundings = Some(surroundings);
        changed
    }
}

impl ElementAnimationSet {
    /// What is under the animation by a script with this number.
    pub fn values_below(&self, id: u64, now: f64) -> AnimationValueMap {
        let mut map = self
            .get_value_map_for_css_animations(now)
            .unwrap_or_default();
        for animation in self.scripted.all.iter().take_while(|a| a.id < id) {
            animation.add_to(&mut map);
        }
        map
    }
}

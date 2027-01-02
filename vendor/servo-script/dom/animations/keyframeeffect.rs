/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! What an animation by a script changes: an element, and keyframes.
//!
//! Aegis patch 104 (D-102): keyframes as an object of lists, their places, errors, pseudo-elements
//! and variables. Servo only read lists of keyframes, and nothing used them.

use std::ffi::CString;
use std::ops::ControlFlow;
use std::ptr::NonNull;
use std::sync::LazyLock;

use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::JSContext;
use js::conversions::{
    ConversionResult, FromJSValConvertible, ToJSValConvertible, jsstr_to_string,
};
use js::gc::{HandleValue, RootedVec};
use js::jsapi::{Heap, JS_GetPropertyById, JSITER_OWNONLY, JSObject};
use js::jsval::{ObjectValue, UndefinedValue};
use js::rust::{
    ForOfIterationFailure, HandleObject, IdVector, IntoHandle, IntoMutableHandle, for_of,
};
use rustc_hash::FxHashMap;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::KeyframeEffectBinding::{
    BaseKeyframe, CompositeOperation, CompositeOperationOrAuto, KeyframeEffectOptions,
};
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::codegen::GenericUnionTypes::{
    StringOrStringSequence, UnrestrictedDoubleOrKeyframeEffectOptions, UnrestrictedDoubleOrString,
};
use script_bindings::conversions::StringificationBehavior;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::inheritance::Castable;
use script_bindings::js::{
    GetPropertyKeys, JS_DefineProperty, JS_GetProperty, JS_IdToValue, JS_NewObject, PropertyFlags,
};
use script_bindings::num::Finite;
use script_bindings::reflector::reflect_dom_object_with_proto;
use script_bindings::root::DomRoot;
use script_bindings::str::DOMString;
use selectors::Parser as _;
use selectors::parser::is_css2_pseudo_element;
use style::animation::AnimationSetKey;
use style::parser::{Parse, ParserContext};
use style::properties::generated::PropertyDeclaration;
use style::properties::longhands::animation_composition::computed_value::single_value::T as AnimationComposition;
use style::properties::{
    Importance, LonghandId, NonCustomPropertyId, PropertyDeclarationBlock, PropertyId,
    SourcePropertyDeclaration,
};
use style::scripted::ScriptedKeyframe;
use style::selector_parser::{PseudoElement, SelectorParser};
use style::stylesheets::{CssRuleType, Origin, UrlExtraData};
use style::values::generics::easing::TimingKeyword;
use style::values::specified::TimingFunction;
use style_traits::{CssWriter, ParsingMode, ToCss};

use crate::css::css::parser_context_for_document;
use crate::dom::Document;
use crate::dom::animationeffect::AnimationEffect;
use crate::dom::bindings::codegen::Bindings::KeyframeEffectBinding::{
    BaseComputedKeyframe, KeyframeEffectMethods,
};
use crate::dom::bindings::root::MutNullableDom;
use crate::dom::element::Element;
use crate::dom::node::Node;
use crate::dom::window::Window;

/// The pseudo-element in an effect: how it is written, and what it is for the style. Animations of
/// one that the engine does not know run, but show nothing.
#[derive(Clone, Debug, JSTraceable, MallocSizeOf)]
pub(crate) struct TargetPseudoElement {
    pub(crate) name: DOMString,
    #[no_trace]
    pub(crate) pseudo_element: Option<PseudoElement>,
}

impl TargetPseudoElement {
    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-pseudo-element-parsing>
    pub(crate) fn parse(window: &Window, name: DOMString) -> Fallible<Self> {
        /// Those that other browsers know and that have no style here.
        const OTHERS: [&str; 5] = [
            "first-letter",
            "first-line",
            "marker",
            "file-selector-button",
            "cue",
        ];
        let full = {
            let text = name.str();
            match text.strip_prefix("::") {
                Some(name) => Some(name.to_ascii_lowercase()),
                None => text
                    .strip_prefix(':')
                    .filter(|name| is_css2_pseudo_element(name))
                    .map(|name| name.to_ascii_lowercase()),
            }
        };
        let wrong = || Error::Syntax(Some("This is no pseudo-element".into()));
        let full = full.ok_or_else(wrong)?;
        let pseudo_element = SelectorParser {
            stylesheet_origin: Origin::Author,
            namespaces: &Default::default(),
            url_data: &UrlExtraData(window.Document().url().get_arc()),
            for_supports_rule: false,
        }
        .parse_pseudo_element(&full)
        .ok();
        if pseudo_element.is_none() &&
            !OTHERS.contains(&&*full) &&
            !full.starts_with("view-transition")
        {
            return Err(wrong());
        }
        Ok(Self {
            name: format!("::{full}").into(),
            pseudo_element,
        })
    }
}

/// <https://drafts.csswg.org/web-animations-1/#keyframeeffect>
#[dom_struct]
pub(crate) struct KeyframeEffect {
    animationeffect: AnimationEffect,

    /// <https://drafts.csswg.org/web-animations-1/#effect-target-target-element>
    target_element: MutNullableDom<Element>,

    /// <https://drafts.csswg.org/web-animations-1/#effect-target-target-pseudo-selector>
    target_pseudo_element: DomRefCell<Option<TargetPseudoElement>>,

    composite: DomRefCell<CompositeOperation>,

    /// <https://drafts.csswg.org/web-animations-1/#keyframe>
    keyframes: DomRefCell<Vec<Keyframe>>,
}

impl KeyframeEffect {
    pub(crate) fn new_inherited(window: &Window) -> Self {
        Self {
            animationeffect: AnimationEffect::new_inherited(window),
            target_element: Default::default(),
            target_pseudo_element: Default::default(),
            composite: DomRefCell::new(CompositeOperation::Replace),
            keyframes: Default::default(),
        }
    }

    fn new_with_proto(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(cx, Box::new(Self::new_inherited(window)), window, proto)
    }

    /// The element, if the effect has one.
    pub(crate) fn target(&self) -> Option<DomRoot<Element>> {
        self.target_element.get()
    }

    pub(crate) fn has_pseudo_element(&self) -> bool {
        self.target_pseudo_element.borrow().is_some()
    }

    /// Whether `getAnimations` with the same pseudo-element means this one.
    pub(crate) fn has_same_pseudo_element(&self, other: Option<&TargetPseudoElement>) -> bool {
        let own = self.target_pseudo_element.borrow();
        own.as_ref().map(|own| &own.name) == other.map(|other| &other.name)
    }

    /// Where the style looks for what this changes. None if it changes nothing that is shown.
    pub(crate) fn style_key(&self) -> Option<AnimationSetKey> {
        let pseudo_element = match &*self.target_pseudo_element.borrow() {
            None => None,
            Some(target) => Some(
                target
                    .pseudo_element
                    .filter(|p| matches!(p, PseudoElement::Before | PseudoElement::After))?,
            ),
        };
        if self.keyframes.borrow().is_empty() {
            return None;
        }
        let node = self.target()?.upcast::<Node>().to_opaque();
        Some(AnimationSetKey::new(node, pseudo_element))
    }

    /// All properties that it changes.
    pub(crate) fn changed_properties(&self) -> style::properties::PropertyDeclarationIdSet {
        let mut all = style::properties::PropertyDeclarationIdSet::default();
        for keyframe in self.keyframes.borrow().iter() {
            for declaration in &keyframe.declarations {
                for property in declaration.block.property_ids().iter() {
                    all.insert(property);
                }
            }
        }
        all
    }

    /// The keyframes as the style takes them.
    /// <https://drafts.csswg.org/web-animations-1/#calculating-computed-keyframes>
    pub(crate) fn scripted_keyframes(&self) -> Vec<ScriptedKeyframe> {
        let own = match *self.composite.borrow() {
            CompositeOperation::Replace => AnimationComposition::Replace,
            CompositeOperation::Add => AnimationComposition::Add,
            CompositeOperation::Accumulate => AnimationComposition::Accumulate,
        };
        self.keyframes
            .borrow()
            .iter()
            .map(|keyframe| {
                // `margin` and `marginLeft` in one keyframe: the one that says less wins.
                let mut parts: Vec<_> = keyframe.declarations.iter().collect();
                parts.sort_by_key(|part| std::cmp::Reverse(part.block.len()));
                let mut declarations = PropertyDeclarationBlock::new();
                for declaration in parts
                    .iter()
                    .flat_map(|part| part.block.normal_declaration_iter())
                {
                    declarations.push(declaration.clone(), Importance::Normal);
                }
                ScriptedKeyframe {
                    offset: keyframe.computed_offset,
                    timing_function: keyframe.easing_function.to_computed_value_without_context(),
                    composition: match keyframe.composite {
                        CompositeOperationOrAuto::Auto => own,
                        CompositeOperationOrAuto::Replace => AnimationComposition::Replace,
                        CompositeOperationOrAuto::Add => AnimationComposition::Add,
                        CompositeOperationOrAuto::Accumulate => AnimationComposition::Accumulate,
                    },
                    declarations,
                }
            })
            .collect()
    }

    /// The style has to work it out again.
    fn look_changed(&self, cx: &mut JSContext) {
        if let Some(animation) = self.upcast::<AnimationEffect>().animation() {
            animation.look_changed(cx);
        }
    }

    /// The steps of the constructor, for [`Element::Animate`] as well.
    pub(crate) fn create(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        target: Option<&Element>,
        keyframes: *mut JSObject,
        options: UnrestrictedDoubleOrKeyframeEffectOptions,
    ) -> Fallible<DomRoot<KeyframeEffect>> {
        // Step 1. Create a new KeyframeEffect object, effect.
        rooted!(&in(cx) let keyframes = keyframes);
        let effect = KeyframeEffect::new_with_proto(cx, window, proto);

        // Step 2. Set the target element of effect to target.
        effect.target_element.set(target);

        // Step 4. Let timing input be the result corresponding to the first matching condition.
        let options = match options {
            UnrestrictedDoubleOrKeyframeEffectOptions::UnrestrictedDouble(duration) => {
                let mut options = KeyframeEffectOptions::default();
                options.parent.duration = UnrestrictedDoubleOrString::UnrestrictedDouble(duration);
                options
            },
            UnrestrictedDoubleOrKeyframeEffectOptions::KeyframeEffectOptions(options) => options,
        };

        // Step 3. Set the target pseudo-selector.
        if let Some(name) = options.pseudoElement {
            *effect.target_pseudo_element.borrow_mut() =
                Some(TargetPseudoElement::parse(window, name)?);
        }

        // Step 5. Call the procedure to update the timing properties of an animation effect.
        effect
            .upcast::<AnimationEffect>()
            .set_timing(options.parent)?;

        // Step 6. Assign the composite property.
        *effect.composite.borrow_mut() = options.composite;

        // Step 7. Initialize the set of keyframes.
        effect.SetKeyframes(cx, keyframes.get())?;
        Ok(effect)
    }
}

impl KeyframeEffectMethods<crate::DomTypeHolder> for KeyframeEffect {
    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-keyframeeffect>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        target: Option<&Element>,
        keyframes: *mut JSObject,
        options: UnrestrictedDoubleOrKeyframeEffectOptions,
    ) -> Fallible<DomRoot<KeyframeEffect>> {
        Self::create(cx, window, proto, target, keyframes, options)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-keyframeeffect-source>
    fn Constructor_(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        source: &KeyframeEffect,
    ) -> Fallible<DomRoot<KeyframeEffect>> {
        let effect = KeyframeEffect::new_with_proto(cx, window, proto);
        effect.target_element.set(source.target().as_deref());
        *effect.target_pseudo_element.borrow_mut() = source.target_pseudo_element.borrow().clone();
        *effect.composite.borrow_mut() = *source.composite.borrow();
        *effect.keyframes.borrow_mut() = source.keyframes.borrow().clone();
        effect
            .upcast::<AnimationEffect>()
            .copy_timing(source.upcast());
        Ok(effect)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-target>
    fn GetTarget(&self) -> Option<DomRoot<Element>> {
        self.target()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-target>
    fn SetTarget(&self, cx: &mut JSContext, target: Option<&Element>) {
        self.target_element.set(target);
        self.look_changed(cx);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-pseudoelement>
    fn GetPseudoElement(&self) -> Option<DOMString> {
        self.target_pseudo_element
            .borrow()
            .as_ref()
            .map(|target| target.name.clone())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-pseudoelement>
    fn SetPseudoElement(&self, cx: &mut JSContext, name: Option<DOMString>) -> ErrorResult {
        let window = self.upcast::<AnimationEffect>().window();
        let target = name
            .map(|name| TargetPseudoElement::parse(window, name))
            .transpose()?;
        *self.target_pseudo_element.borrow_mut() = target;
        self.look_changed(cx);
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-composite>
    fn Composite(&self) -> CompositeOperation {
        *self.composite.borrow()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-composite>
    fn SetComposite(&self, cx: &mut JSContext, composite: CompositeOperation) {
        *self.composite.borrow_mut() = composite;
        self.look_changed(cx);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-getkeyframes>
    fn GetKeyframes(
        &self,
        cx: &mut JSContext,
        result: &mut RootedVec<'_, Box<Heap<*mut JSObject>>>,
    ) -> Fallible<()> {
        let window = self.upcast::<AnimationEffect>().window();

        // Step 1. Let result be an empty sequence of objects.
        debug_assert!(result.is_empty());

        // Step 2. Let keyframes be one of the following:
        // If this keyframe effect is associated with a CSSAnimation, and its keyframes have not been replaced
        // by a successful call to setKeyframes(),
        // the computed keyframes for this keyframe effect.
        // Otherwise,
        // the result of applying the procedure compute missing keyframe offsets to the keyframes for this keyframe effect.
        let keyframes = self.keyframes.borrow();

        // Step 3. For each keyframe in keyframes perform the following steps:
        for keyframe in keyframes.iter() {
            // Step 3.1 Initialize a dictionary object, output keyframe, using the following definition:
            // Step 3.2 Set the offset, computedOffset, easing, and composite members of output keyframe
            // to the respective keyframe offset, computed keyframe offset, keyframe-specific easing function,
            // and keyframe-specific composite operation values of keyframe.
            let base_keyframe = BaseComputedKeyframe {
                composite: keyframe.composite,
                offset: keyframe.offset,
                computedOffset: Finite::new(keyframe.computed_offset),
                easing: keyframe.easing_function.to_css_string().into(),
            };
            rooted!(&in(cx) let mut output_keyframe = JS_NewObject(cx, None));
            base_keyframe.to_jsobject(cx, output_keyframe.handle_mut());

            // Step 3.3 For each animation property-value pair declaration in keyframe, perform the following steps:
            for property_value_pair in &keyframe.declarations {
                // Step 3.3.1 Let property name be the result of applying the animation property name to IDL attribute
                // name algorithm to the property name of declaration.
                let mut property_name = String::new();
                let mut writer = CssWriter::new(&mut property_name);
                if property_value_pair.property_id.to_css(&mut writer).is_err() {
                    continue;
                }
                let property_name = if property_name.starts_with("--") {
                    property_name
                } else {
                    animation_property_name_to_idl_attribute_name(&property_name)
                };

                // Step 3.3.2 Let IDL value be the result of serializing the property value of declaration
                // by passing declaration to the algorithm to serialize a CSS value [CSSOM].
                let mut value_string = String::new();
                let is_single_value_value_to_css = {
                    let mut layout = window.layout_mut();
                    property_value_pair.block.single_value_to_css(
                        &property_value_pair.property_id,
                        &mut value_string,
                        None,
                        layout.stylist_mut(),
                    )
                };
                if is_single_value_value_to_css.is_err() {
                    continue;
                }

                // Step 3.3.3 Let value be the result of converting IDL value to an ECMAScript String value.
                rooted!(&in(cx) let mut value = UndefinedValue());
                value_string.to_jsval(cx, value.handle_mut());

                // Step 3.3.4 Call the [[DefineOwnProperty]] internal method on output keyframe with property
                // name property name, Property Descriptor { [[Writable]]: true, [[Enumerable]]: true, [[Configurable]]:
                // true, [[Value]]: value } and Boolean flag false.
                let Ok(property_name) = CString::new(property_name) else {
                    continue;
                };

                let success = JS_DefineProperty(
                    cx,
                    output_keyframe.handle(),
                    &property_name,
                    value.handle(),
                    PropertyFlags::ENUMERABLE |
                        PropertyFlags::WRITABLE |
                        PropertyFlags::CONFIGURABLE,
                );
                if !success {
                    if cfg!(debug_assertions) {
                        unreachable!("Setting a property on output_keyframe should never fail");
                    }
                    return Err(Error::Operation(None));
                }
            }

            // Step 3.4 Append output keyframe to result.
            result.push(Heap::boxed(output_keyframe.get()))
        }

        // Step 4. Return result.
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-setkeyframes>
    fn SetKeyframes(&self, cx: &mut JSContext, keyframes: *mut JSObject) -> ErrorResult {
        // > This effect’s set of keyframes is replaced with the result of performing the procedure to
        // > process a keyframes argument. If that procedure throws an exception, this effect’s
        // > keyframes are not modified.
        let document = self.upcast::<AnimationEffect>().window().Document();
        let keyframes = process_a_keyframes_argument(cx, &document, keyframes)?;
        *self.keyframes.safe_borrow_mut(cx.no_gc()) = keyframes;
        self.look_changed(cx);
        Ok(())
    }
}

/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframes-argument>
fn process_a_keyframes_argument(
    cx: &mut JSContext,
    document: &Document,
    keyframes: *mut JSObject,
) -> Fallible<Vec<Keyframe>> {
    // Step 1. If object is null, return an empty sequence of keyframes.
    if keyframes.is_null() {
        return Ok(Vec::new());
    }

    // Step 3. Let method be the result of GetMethod(object, @@iterator).
    // Step 4. Check the completion record of method.
    // Step 5. Perform the steps corresponding to the first matching condition below:
    rooted!(&in(cx) let iterable = ObjectValue(keyframes));
    let mut keyframes = Vec::new();
    let result = for_of(cx, iterable.handle(), |cx, iterator_element| {
        // Step 5.3.6 If Type(nextItem) is not Undefined, Null or Object, then throw a TypeError
        // and abort these steps.
        if !iterator_element.is_null_or_undefined() && !iterator_element.is_object() {
            return Err(ForOfIterationFailure::Other(Error::Type(
                c"Keyframe must be an object, null or undefined".to_owned(),
            )));
        }

        // Step 5.3.7 Append to processed keyframes the result of running the procedure to process a
        // keyframe-like object passing nextItem as the keyframe input with the allow lists flag set to false.
        keyframes.push(process_a_keyframe_like_object(
            cx,
            document,
            iterator_element,
        )?);

        Ok(ControlFlow::Continue(()))
    });
    let is_list = match result {
        Ok(()) => true,
        Err(ForOfIterationFailure::ValueIsNotIterable) => {
            keyframes = process_lists_of_values(cx, document, iterable.handle())?;
            false
        },
        Err(ForOfIterationFailure::JSFailed) => return Err(Error::JSFailed),
        Err(ForOfIterationFailure::Other(error)) => return Err(error),
    };

    // Step 6. If processed keyframes is not loosely sorted by offset, throw a TypeError.
    // Step 7. If there exist any keyframe in processed keyframes whose keyframe offset is non-null
    // and less than zero or greater than one, throw a TypeError.
    let mut last = 0.;
    for offset in keyframes.iter().filter_map(|keyframe| keyframe.offset) {
        if !(last..=1.).contains(&*offset) {
            return Err(Error::Type(
                c"The offsets of keyframes go from 0 to 1 and never back".to_owned(),
            ));
        }
        last = *offset;
    }

    // The ones of an object of lists have their places already.
    if is_list {
        compute_missing_offsets(&mut keyframes);
    }
    Ok(keyframes)
}

/// <https://drafts.csswg.org/web-animations-1/#compute-missing-keyframe-offsets>
fn compute_missing_offsets(keyframes: &mut [Keyframe]) {
    let count = keyframes.len();
    let mut last = 0;
    for index in 0..count {
        let given = keyframes[index].offset.map(|offset| *offset);
        let offset = match given {
            Some(offset) => offset,
            None if index + 1 == count => 1.,
            None if index == 0 => 0.,
            // The next one with a place puts these at equal distances.
            None => continue,
        };
        keyframes[index].computed_offset = offset;
        let start = keyframes[last].computed_offset;
        for between in last + 1..index {
            keyframes[between].computed_offset =
                start + (offset - start) * (between - last) as f64 / (index - last) as f64;
        }
        last = index;
    }
}

/// An object with lists of values, such as `{opacity: [0, 1]}`. Step 5, "Otherwise", of
/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframes-argument>
fn process_lists_of_values(
    cx: &mut JSContext,
    document: &Document,
    input: HandleValue,
) -> Fallible<Vec<Keyframe>> {
    rooted!(&in(cx) let object = input.to_object());
    let offsets = list_of_offsets(cx, object.handle())?;
    let easings = strings_of(cx, object.handle(), c"easing")?
        .iter()
        .map(|easing| parse_easing(document, easing))
        .collect::<Fallible<Vec<_>>>()?;
    let composites = strings_of(cx, object.handle(), c"composite")?
        .iter()
        .map(|name| {
            Ok(match &*name.str() {
                "replace" => CompositeOperationOrAuto::Replace,
                "add" => CompositeOperationOrAuto::Add,
                "accumulate" => CompositeOperationOrAuto::Accumulate,
                "auto" => CompositeOperationOrAuto::Auto,
                _ => {
                    return Err(Error::Type(
                        c"This is no way to put keyframes over others".to_owned(),
                    ));
                },
            })
        })
        .collect::<Fallible<Vec<_>>>()?;

    let mut keyframes: Vec<Keyframe> = Vec::new();
    for_each_property(cx, object.handle(), |cx, property, value| {
        let values = texts_of(cx, value)?;
        for (index, value) in values.iter().enumerate() {
            let computed_offset = if values.len() == 1 {
                1.
            } else {
                index as f64 / (values.len() - 1) as f64
            };
            let place = keyframes.partition_point(|k| k.computed_offset < computed_offset);
            if keyframes
                .get(place)
                .is_none_or(|k| k.computed_offset != computed_offset)
            {
                keyframes.insert(
                    place,
                    Keyframe {
                        computed_offset,
                        ..Keyframe::new()
                    },
                );
            }
            if let Some(declaration) =
                parse_single_property_declaration(document, property.clone(), &value.str())
            {
                keyframes[place].declarations.push(declaration);
            }
        }
        Ok(())
    })?;

    for (keyframe, offset) in keyframes.iter_mut().zip(offsets) {
        keyframe.offset = offset;
        if let Some(offset) = offset {
            keyframe.computed_offset = *offset;
        }
    }
    if !easings.is_empty() {
        for (keyframe, easing) in keyframes.iter_mut().zip(easings.iter().cycle()) {
            keyframe.easing_function = easing.clone();
        }
    }
    if !composites.is_empty() {
        for (keyframe, composite) in keyframes.iter_mut().zip(composites.iter().cycle()) {
            keyframe.composite = *composite;
        }
    }
    Ok(keyframes)
}

/// One value or several, as text.
fn texts_of(cx: &mut JSContext, value: HandleValue) -> Fallible<Vec<DOMString>> {
    match StringOrStringSequence::from_jsval(cx, value, ()) {
        Ok(ConversionResult::Success(StringOrStringSequence::String(value))) => Ok(vec![value]),
        Ok(ConversionResult::Success(StringOrStringSequence::StringSequence(values))) => Ok(values),
        Ok(ConversionResult::Failure(message)) => Err(Error::Type(message.into_owned())),
        Err(()) => Err(Error::JSFailed),
    }
}

fn strings_of(
    cx: &mut JSContext,
    object: HandleObject,
    name: &std::ffi::CStr,
) -> Fallible<Vec<DOMString>> {
    rooted!(&in(cx) let mut value = UndefinedValue());
    if !JS_GetProperty(cx, object, name, value.handle_mut()) {
        return Err(Error::JSFailed);
    }
    if value.is_undefined() {
        return Ok(Vec::new());
    }
    texts_of(cx, value.handle())
}

/// `(double? or sequence<double?>) offset = []`
fn list_of_offsets(cx: &mut JSContext, object: HandleObject) -> Fallible<Vec<Option<Finite<f64>>>> {
    fn offset(cx: &mut JSContext, value: HandleValue) -> Fallible<Option<Finite<f64>>> {
        match Option::<Finite<f64>>::from_jsval(cx, value, ()) {
            Ok(ConversionResult::Success(offset)) => Ok(offset),
            Ok(ConversionResult::Failure(message)) => Err(Error::Type(message.into_owned())),
            Err(()) => Err(Error::JSFailed),
        }
    }
    rooted!(&in(cx) let mut value = UndefinedValue());
    if !JS_GetProperty(cx, object, c"offset", value.handle_mut()) {
        return Err(Error::JSFailed);
    }
    if value.is_undefined() {
        return Ok(Vec::new());
    }
    if !value.is_object() {
        return Ok(vec![offset(cx, value.handle())?]);
    }
    let mut offsets = Vec::new();
    match for_of(cx, value.handle(), |cx, item| {
        offsets.push(offset(cx, item)?);
        Ok(ControlFlow::Continue(()))
    }) {
        Ok(()) => Ok(offsets),
        Err(ForOfIterationFailure::ValueIsNotIterable) => {
            Ok(vec![offset(cx, value.handle())?])
        },
        Err(ForOfIterationFailure::JSFailed) => Err(Error::JSFailed),
        Err(ForOfIterationFailure::Other(error)) => Err(error),
    }
}

fn parse_easing(document: &Document, text: &DOMString) -> Fallible<TimingFunction> {
    let url = document.url().into_url().into();
    let context =
        parser_context_for_document(document, CssRuleType::Style, ParsingMode::DEFAULT, &url);
    Parser::new(&text.str())
        .parse_entirely(|parser| TimingFunction::parse(&context, parser))
        .map_err(|_| Error::Type(c"\"easing\" is not a valid timing function".to_owned()))
}

/// <https://drafts.csswg.org/web-animations-1/#keyframe>
#[derive(Clone, JSTraceable, MallocSizeOf)]
struct Keyframe {
    /// As the page gave it.
    offset: Option<Finite<f64>>,
    /// Where it really is, from 0 to 1.
    computed_offset: f64,
    #[no_trace]
    easing_function: TimingFunction,
    composite: CompositeOperationOrAuto,
    declarations: Vec<KeyframePropertyDeclaration>,
}

impl Keyframe {
    fn new() -> Self {
        Self {
            offset: None,
            computed_offset: 0.,
            easing_function: TimingFunction::Keyword(TimingKeyword::Linear),
            composite: CompositeOperationOrAuto::Auto,
            declarations: Vec::new(),
        }
    }
}

#[derive(Clone, JSTraceable, MallocSizeOf)]
struct KeyframePropertyDeclaration {
    #[no_trace]
    property_id: PropertyId,
    /// The block is known to only contain declarations for `property_id`. There might
    /// be more than one value if `property_id` is a shorthand.
    #[no_trace]
    block: PropertyDeclarationBlock,
}

/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframe-like-object>, for a keyframe in a
/// list. [`process_lists_of_values`] has the other kind.
fn process_a_keyframe_like_object(
    cx: &mut JSContext,
    document: &Document,
    keyframe_input: HandleValue,
) -> Fallible<Keyframe> {
    // Step 1. Run the procedure to convert an ECMAScript value to a dictionary type.
    let base = match BaseKeyframe::from_jsval(cx, keyframe_input, ()) {
        Ok(ConversionResult::Success(base)) => base,
        Ok(ConversionResult::Failure(message)) => return Err(Error::Type(message.into_owned())),
        Err(()) => return Err(Error::JSFailed),
    };
    let mut keyframe = Keyframe {
        offset: base.offset,
        easing_function: parse_easing(document, &base.easing)?,
        composite: base.composite,
        ..Keyframe::new()
    };

    // Step 2. If keyframe input is null or undefined, return keyframe output.
    if keyframe_input.is_null_or_undefined() {
        return Ok(keyframe);
    }

    // Steps 3 - 6.
    rooted!(&in(cx) let object = keyframe_input.to_object());
    for_each_property(cx, object.handle(), |cx, property, value| {
        let value = match DOMString::from_jsval(cx, value, StringificationBehavior::Default) {
            Ok(ConversionResult::Success(value)) => value,
            Ok(ConversionResult::Failure(message)) => {
                return Err(Error::Type(message.into_owned()));
            },
            Err(()) => return Err(Error::JSFailed),
        };
        // > If the property value is invalid, it is ignored.
        if let Some(declaration) =
            parse_single_property_declaration(document, property, &value.str())
        {
            keyframe.declarations.push(declaration);
        }
        Ok(())
    })?;
    Ok(keyframe)
}

/// Calls `found` with each property of a page's object that names a CSS property which can be
/// animated, and its value.
///
/// The spec tells us to iterate over all animatable properties and see if they're defined
/// on the object. Instead we can iterate over the own properties of the object and see
/// if they're animated properties, that's easier.
#[expect(unsafe_code)]
fn for_each_property(
    cx: &mut JSContext,
    object: HandleObject,
    mut found: impl FnMut(&mut JSContext, PropertyId, HandleValue) -> ErrorResult,
) -> ErrorResult {
    let mut ids = IdVector::new(cx);
    if !GetPropertyKeys(cx, object, JSITER_OWNONLY, ids.handle_mut()) {
        return Err(Error::JSFailed);
    }

    for id in ids.iter() {
        rooted!(&in(cx) let id = *id);

        // See if the id for the current property on the object represents a animatable CSS property.
        if !id.is_string() {
            continue;
        }
        rooted!(&in(cx) let mut key_value = UndefinedValue());
        if !JS_IdToValue(cx, id.handle().get(), key_value.handle_mut()) {
            return Err(Error::JSFailed);
        }
        rooted!(&in(cx) let js_string = key_value.to_string());
        let Some(js_string) = NonNull::new(js_string.get()) else {
            continue;
        };
        let property_name = unsafe { jsstr_to_string(cx, js_string) };

        let property = if property_name.starts_with("--") {
            PropertyId::parse_enabled_for_all_content(&property_name).ok()
        } else {
            lookup_css_property_by_idl_attribute_name(&property_name).map(PropertyId::NonCustom)
        };
        let Some(property) = property else {
            continue;
        };

        // Step 6.1 Let raw value be the result of calling the [[Get]] internal method on keyframe input,
        // with property name as the property key and keyframe input as the receiver.
        // Step 6.2 Check the completion record of raw value.
        rooted!(&in(cx) let mut value = UndefinedValue());
        if !unsafe {
            JS_GetPropertyById(
                cx.raw_cx(),
                object.into_handle(),
                id.handle().into_handle(),
                value.handle_mut().into_handle_mut(),
            )
        } {
            return Err(Error::JSFailed);
        }
        found(cx, property, value.handle())?;
    }
    Ok(())
}

/// Parses `input` as a value for `property`, returning `None` on failure.
fn parse_single_property_declaration(
    document: &Document,
    property: PropertyId,
    input: &str,
) -> Option<KeyframePropertyDeclaration> {
    let url = document.url().into_url().into();
    let mut parser_context: ParserContext<'_> =
        parser_context_for_document(document, CssRuleType::Style, ParsingMode::DEFAULT, &url);
    let mut declaration = SourcePropertyDeclaration::default();
    let mut parser = Parser::new(input);

    // TODO: Consider reporting parse errors somewhere useful, like the devtools console.
    parser
        .parse_entirely(|parser| {
            PropertyDeclaration::parse_into(
                &mut declaration,
                property.clone(),
                &mut parser_context,
                parser,
            )
        })
        .ok()?;

    let mut block = PropertyDeclarationBlock::new();
    block.extend(declaration.drain(), Importance::Normal);

    Some(KeyframePropertyDeclaration {
        property_id: property,
        block,
    })
}

/// This is the inverse of <https://drafts.csswg.org/web-animations-1/#animation-property-name-to-idl-attribute-name>.
fn lookup_css_property_by_idl_attribute_name(attribute_name: &str) -> Option<NonCustomPropertyId> {
    // Step 2. If property refers to the CSS float property, return the string "cssFloat".
    if attribute_name == "cssFloat" {
        return Some(LonghandId::Float.into());
    }

    // Step 3. If property refers to the CSS offset property, return the string "cssOffset".
    // NOTE: "offset" is not supported yet.

    // Step 4. Otherwise, return the result of applying the CSS property to IDL attribute algorithm
    // [CSSOM] to property.
    static IDL_ATTRIBUTE_TO_ANIMATED_PROPERTY_LOOKUP_TABLE: LazyLock<
        FxHashMap<String, NonCustomPropertyId>,
    > = LazyLock::new(|| {
        log::debug!("Initializing map from IDL attribute names to CSS properties");

        NonCustomPropertyId::iter()
            .filter(|non_custom_property| non_custom_property.is_animatable())
            .filter(|non_custom_property| {
                non_custom_property
                    .to_property_id()
                    .enabled_for_all_content()
            })
            .map(|non_custom_property| {
                let idl_attribute_name =
                    animation_property_name_to_idl_attribute_name(non_custom_property.name());
                (idl_attribute_name, non_custom_property)
            })
            .collect()
    });
    IDL_ATTRIBUTE_TO_ANIMATED_PROPERTY_LOOKUP_TABLE
        .get(attribute_name)
        .copied()
}

/// <https://drafts.csswg.org/web-animations-1/#animation-property-name-to-idl-attribute-name>
///
/// # Panics
/// Panics when the property name is empty or consists only of `-` characters.
/// In general it is assumed that `property_name` is a CSS property.
fn animation_property_name_to_idl_attribute_name(property_name: &str) -> String {
    let mut idl_attribute_name = String::with_capacity(property_name.len());

    let mut chunks = property_name.split('-');
    let Some(first_chunk) = chunks.next() else {
        unreachable!("CSS property name should not consist only of dashes");
    };
    idl_attribute_name.push_str(first_chunk);
    for chunk in chunks {
        let mut characters = chunk.chars();
        let Some(to_capitalize) = characters.next() else {
            continue;
        };
        idl_attribute_name.push(to_capitalize.to_ascii_uppercase());
        idl_attribute_name.push_str(characters.as_str());
    }

    idl_attribute_name
}

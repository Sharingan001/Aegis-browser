/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack

[Exposed=Window]
interface MediaStreamTrack : EventTarget {
    readonly        attribute DOMString kind;
    readonly        attribute DOMString id;
    // Aegis patch 84.
    readonly        attribute DOMString label;
                    attribute boolean enabled;
    readonly        attribute boolean muted;
    //                 attribute EventHandler onmute;
    //                 attribute EventHandler onunmute;
    readonly        attribute MediaStreamTrackState readyState;
                    attribute EventHandler onended;
    MediaStreamTrack clone();
    undefined stop();
    MediaTrackCapabilities getCapabilities();
    // MediaTrackConstraints getConstraints();
    MediaTrackSettings getSettings();
    Promise<undefined> applyConstraints(optional MediaTrackConstraints constraints = {});
};

enum MediaStreamTrackState { "live", "ended" };

dictionary MediaTrackSettings {
    unsigned long width;
    unsigned long height;
};

dictionary MediaTrackCapabilities {
    ULongRange width;
    ULongRange height;
};

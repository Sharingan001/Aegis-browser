// Runs in pages of YouTube before their own scripts, with the rights of the page, while ads are
// blocked there (D-078). YouTube sends its ads inside the answer about the film, from its own
// servers, so no list can stop them. This takes them out before the player reads the answer.
(() => {
    if (!/(^|\.)youtube(-nocookie)?\.com$/.test(location.hostname)) return;
    const ADS = ['adPlacements', 'adSlots', 'playerAds', 'adBreakHeartbeatParams'];
    const isThing = (value) => typeof value === 'object' && value !== null;
    const clean = (answer) => {
        for (const part of Array.isArray(answer) ? answer : [answer]) {
            if (!isThing(part)) continue;
            for (const film of [part, part.playerResponse, part.response?.playerResponse]) {
                if (isThing(film)) for (const ad of ADS) delete film[ad];
            }
            // Ads between short films.
            for (const list of [part.entries, part.reelWatchSequenceResponse?.entries]) {
                if (!Array.isArray(list)) continue;
                const films = list.filter((entry) =>
                    !entry?.command?.reelWatchEndpoint?.adClientParams?.isAd);
                if (films.length < list.length) list.splice(0, list.length, ...films);
            }
        }
        return answer;
    };
    JSON.parse = new Proxy(JSON.parse, {
        apply: (parse, on, given) => clean(Reflect.apply(parse, on, given)),
    });
    Response.prototype.json = new Proxy(Response.prototype.json, {
        apply: (json, on, given) => Reflect.apply(json, on, given).then(clean),
    });
    // What the page brings along itself is written into it as a script, not as JSON.
    for (const name of ['ytInitialPlayerResponse', 'ytInitialReelWatchSequenceResponse']) {
        let value;
        Object.defineProperty(window, name, {
            configurable: true,
            enumerable: true,
            get: () => value,
            set: (answer) => { value = clean(answer); },
        });
    }
})();

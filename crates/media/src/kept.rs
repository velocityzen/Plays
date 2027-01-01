//! The frames that a player keeps in the cache of its file (`frame_cache`).
//!
//! This module tells the cache which frames to take and how the player plays.
//! During a pause, it also fills the cache around the playhead.

use std::sync::Arc;

use super::decoder::{Around, Prefetch, SeekMode};
use super::frame_cache::{Found, FrameCache, Made, Place};

pub(super) struct KeptFrames {
    /// Fills the cache around the playhead while paused: started once
    /// that's wanted, if it prefetches.
    pub(super) prefetch: Option<Prefetch>,
    prefetches: bool,
    /// How it last told the cache its player plays: at what speed after
    /// which seek, or not.
    told_playing: Option<(f64, u64)>,
    /// What it last told the cache it takes: frames made so, or none.
    /// `None` till it's told it anything, and once the cache let go of its
    /// frames by itself, or its player joined another.
    told_takes: Option<Option<Made>>,
    /// What it last had its prefetch fill the cache around.
    told_around: Option<Around>,
    /// The seek it last had the file's caches balanced for, as this one
    /// kept less than it wanted.
    balanced_for: u64,
    /// The app's caches are to be balanced, as its player is wanted more or
    /// less than it was (`Files::balance`).
    unbalanced: bool,
}

impl KeptFrames {
    /// Filling the cache around where its player's paused, if it
    /// `prefetches`.
    pub(super) fn new(prefetches: bool) -> Self {
        Self {
            prefetch: None,
            prefetches,
            told_playing: None,
            told_takes: None,
            told_around: None,
            balanced_for: 0,
            unbalanced: false,
        }
    }

    pub(super) fn prefetches(&self) -> bool {
        self.prefetches
    }

    /// Keep the frames its player decodes in `place`, made as `takes` says,
    /// telling the cache how it plays: at the speed `playing`, if it does,
    /// from `position` after the seek numbered `seek`. Where it takes none,
    /// let go of those kept.
    pub(super) fn keep(
        &mut self,
        Place { cache, taker }: &Place,
        takes: Option<Made>,
        playing: Option<f64>,
        (position, seek): (f64, u64),
    ) {
        let taker = *taker;
        cache.drawn_now();
        // Told only what changed: each tick of each block tells it.
        let mut told = false;
        if self.told_takes != Some(takes) {
            self.told_takes = Some(takes);
            told = true;
            match takes {
                Some(made) => cache.open_for(taker, made),
                None => cache.close_for(taker),
            }
        }
        if takes.is_some() {
            let plays = playing.map(|speed| (speed, seek));
            if plays != self.told_playing {
                self.told_playing = plays;
                told = true;
                cache.play_for(taker, playing, position);
            }
        } else {
            self.told_playing = None;
            self.stop_filling();
        }
        // Over their budget, the caches of players wanted more now keep
        // more: of one playing, or one keeping less than it wants that
        // seeks, as it's drawn later than those that don't.
        if told || (cache.is_short() && self.balanced_for != seek) {
            self.balanced_for = seek;
            self.unbalanced = true;
        }
    }

    /// Let go of those kept, as they're made otherwise from now on: told
    /// anew what it takes.
    pub(super) fn close(&mut self, place: &Place) {
        place.cache.close_for(place.taker);
        self.forget_told();
    }

    /// Its player joined another cache: that one is told all of it, and
    /// another thread fills it.
    pub(super) fn joined(&mut self) {
        self.forget_told();
        (self.prefetch, self.told_around) = (None, None);
    }

    /// Whether the app's caches are to be balanced since this was last
    /// `balanced`.
    pub(super) fn is_unbalanced(&self) -> bool {
        self.unbalanced
    }

    pub(super) fn balanced(&mut self) {
        self.unbalanced = false;
    }

    /// Tell the cache all of it anew, as it let go of what it was told.
    pub(super) fn forget_told(&mut self) {
        (self.told_takes, self.told_playing) = (None, None);
    }

    /// Where the seek numbered `serial` to `time` lands and the frame it
    /// shows there, if that frame is kept, `made` so: an exact seek's or a
    /// scrub's, at `time`; a skip's where the demuxer lands it, else at
    /// `time` if that one is.
    pub(super) fn find(
        Place { cache, taker }: &Place,
        made: Made,
        (time, mode): (f64, SeekMode),
        serial: u64,
    ) -> Option<(f64, Found)> {
        let taker = *taker;
        let exact = || (cache.find_for(taker, made, time, serial)).map(|found| (time, found));
        match mode {
            SeekMode::Exact | SeekMode::Scrub => exact(),
            SeekMode::Skip { forward } => {
                (cache.land_for(taker, made, time, forward, serial)).or_else(exact)
            }
            // A frame decoded again isn't one kept.
            SeekMode::Frame { .. } | SeekMode::Live => None,
        }
    }

    /// Fill the cache of `place` around `around`, or nothing: `start`ed the
    /// first time there's something to fill.
    pub(super) fn fill(
        &mut self,
        around: Option<Around>,
        place: &Place,
        start: impl FnOnce(Arc<FrameCache>) -> Prefetch,
    ) {
        if around.is_some() && self.prefetch.is_none() {
            self.prefetch = Some(start(place.cache.clone()));
        }
        self.want(around);
    }

    /// Fill it no further.
    pub(super) fn stop_filling(&mut self) {
        self.want(None);
    }

    fn want(&mut self, around: Option<Around>) {
        if let Some(prefetch) = &self.prefetch
            && around != self.told_around
        {
            self.told_around = around;
            prefetch.want(around);
        }
    }
}

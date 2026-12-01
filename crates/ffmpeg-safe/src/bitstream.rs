//! FFmpeg's bitstream filters, which ffmpeg-next has none of: one made
//! for a stream's packets, rewriting each as it's handed one.

use std::ffi::CStr;
use std::ptr;

use ffmpeg_next::packet::{Mut, Ref};
use ffmpeg_next::{Error, Packet, Rational, codec, ffi};

/// One of FFmpeg's bitstream filters that gives a packet for each it's
/// given, as `h264_metadata` does, made for one stream's packets.
pub struct BitstreamFilter {
    context: *mut ffi::AVBSFContext,
}

// SAFETY: the context is owned here, and used by one thread at a time.
unsafe impl Send for BitstreamFilter {}

impl Drop for BitstreamFilter {
    fn drop(&mut self) {
        // SAFETY: the context was allocated in `new`, and is freed once.
        unsafe { ffi::av_bsf_free(&mut self.context) };
    }
}

/// `code`, an FFmpeg call's result, as an error where it's one.
fn check(code: i32) -> Result<(), Error> {
    if code < 0 {
        Err(Error::from(code))
    } else {
        Ok(())
    }
}

impl BitstreamFilter {
    /// FFmpeg's filter `name` with `options` set, each an option and its
    /// value as FFmpeg's command line takes them, for packets of a stream
    /// of `parameters` timed in `time_base`.
    pub fn new(
        name: &CStr,
        options: &[(&CStr, &CStr)],
        parameters: &codec::Parameters,
        time_base: Rational,
    ) -> Result<Self, Error> {
        // SAFETY: `name` is a C string; the filter found is FFmpeg's own,
        // static.
        let filter = unsafe { ffi::av_bsf_get_by_name(name.as_ptr()) };
        if filter.is_null() {
            return Err(Error::BsfNotFound);
        }
        let mut context = ptr::null_mut();
        // SAFETY: `filter` is FFmpeg's; the context is written on success.
        check(unsafe { ffi::av_bsf_alloc(filter, &mut context) })?;
        // Freed on any error from here.
        let made = Self { context };
        // SAFETY: the context was just allocated and isn't yet initialized;
        // its input parameters are its own, and `parameters` are valid. Its
        // options are searched for in its filter's own, which it reaches as
        // its child.
        unsafe {
            check(ffi::avcodec_parameters_copy(
                (*context).par_in,
                parameters.as_ptr(),
            ))?;
            (*context).time_base_in = time_base.into();
            for (option, value) in options {
                check(ffi::av_opt_set(
                    context.cast(),
                    option.as_ptr(),
                    value.as_ptr(),
                    ffi::AV_OPT_SEARCH_CHILDREN,
                ))?;
            }
            check(ffi::av_bsf_init(context))?;
        }
        Ok(made)
    }

    /// The parameters of the stream it gives: those it was made for, with
    /// what it rewrote of their header, as a global header's parameter
    /// sets.
    pub fn parameters(&self) -> Result<codec::Parameters, Error> {
        let mut parameters = codec::Parameters::new();
        // SAFETY: the context is initialized, so its output parameters are
        // set; `parameters` were just allocated, and are owned here.
        check(unsafe {
            ffi::avcodec_parameters_copy(parameters.as_mut_ptr(), (*self.context).par_out)
        })?;
        Ok(parameters)
    }

    /// Rewrite `packet`. Where that fails, which has FFmpeg drop it, it's
    /// left as it was, and the filter is ready for the next.
    pub fn rewrite(&mut self, packet: &mut Packet) -> Result<(), Error> {
        let mut kept = Packet::empty();
        // SAFETY: both packets are valid, and `kept` is blank: it's given
        // a reference to `packet`'s data, or a copy where it has none.
        check(unsafe { ffi::av_packet_ref(kept.as_mut_ptr(), packet.as_ptr()) })?;
        // SAFETY: the context is initialized, and `packet` valid. Sent, its
        // data is the context's and `packet` is blank; turned away, it's as
        // it was.
        let sent = check(unsafe { ffi::av_bsf_send_packet(self.context, packet.as_mut_ptr()) });
        let rewritten = sent.and_then(|()| {
            // SAFETY: the context is initialized, and `packet` blank, as
            // receiving needs.
            check(unsafe { ffi::av_bsf_receive_packet(self.context, packet.as_mut_ptr()) })
        });
        if let Err(err) = rewritten {
            // SAFETY: the context is initialized, and both packets valid:
            // whatever `packet` holds is let go, and it takes `kept`'s.
            unsafe {
                ffi::av_bsf_flush(self.context);
                ffi::av_packet_unref(packet.as_mut_ptr());
                ffi::av_packet_move_ref(packet.as_mut_ptr(), kept.as_mut_ptr());
            }
            return Err(err);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/bitstream.rs"]
mod tests;

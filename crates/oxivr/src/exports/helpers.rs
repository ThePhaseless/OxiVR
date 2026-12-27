//! Matrices, eye poses, WAV files and haptics clips.
#![cfg(windows)]

use std::ffi::c_void;
use std::{mem, slice};

use oxivr_core::abi::*;
use oxivr_core::{helpers, wav};
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};

use super::frame::ovr_GetPredictedDisplayTime;
use super::tracking::ovr_GetTrackingState;
use crate::guard::{OvrError, Result, guard, guard_result};
use crate::xr::now;

// These are normally compiled into the game.

const _: FnMatrix4fProjection = ovrMatrix4f_Projection;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrMatrix4f_Projection(
    fov: FovPort,
    near: f32,
    far: f32,
    flags: u32,
) -> Matrix4f {
    guard(Matrix4f::default(), || {
        Ok(helpers::projection(fov, near, far, flags))
    })
}

const _: FnMatrix4fOrthoSubProjection = ovrMatrix4f_OrthoSubProjection;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrMatrix4f_OrthoSubProjection(
    projection: Matrix4f,
    ortho_scale: Vector2f,
    ortho_distance: f32,
    hmd_to_eye_offset_x: f32,
) -> Matrix4f {
    guard(Matrix4f::default(), || {
        Ok(helpers::ortho_sub_projection(
            &projection,
            ortho_scale,
            ortho_distance,
            hmd_to_eye_offset_x,
        ))
    })
}

const _: FnTimewarpProjectionDescFromProjection = ovrTimewarpProjectionDesc_FromProjection;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrTimewarpProjectionDesc_FromProjection(
    projection: Matrix4f,
    flags: u32,
) -> TimewarpProjectionDesc {
    guard(TimewarpProjectionDesc::default(), || {
        Ok(helpers::timewarp(&projection, flags))
    })
}

/// # Safety
///
/// See the contract in `exports`. Both may be the same pose.
unsafe fn flip(input: *const Posef, output: *mut Posef) {
    if !input.is_null() && !output.is_null() {
        // SAFETY: the caller vouches for both.
        unsafe { output.write(helpers::flip_handedness(input.read())) };
    }
}

const _: FnPosefFlipHandedness = ovrPosef_FlipHandedness;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovrPosef_FlipHandedness(input: *const Posef, output: *mut Posef) {
    // SAFETY: see the contract in `exports`.
    guard((), || {
        unsafe { flip(input, output) };
        Ok(())
    })
}

/// `head` is asked only when there is something to do.
///
/// # Safety
///
/// See the contract in `exports`. LibOVR defines both arrays with two entries.
unsafe fn eye_poses(head: impl FnOnce() -> Posef, offsets: *const Vector3f, output: *mut Posef) {
    if !offsets.is_null() && !output.is_null() {
        // SAFETY: the caller vouches for both.
        unsafe {
            let poses = helpers::eye_poses(head(), offsets.cast::<[Vector3f; 2]>().read());
            output.cast::<[Posef; 2]>().write(poses);
        }
    }
}

const _: FnCalcEyePoses = ovr_CalcEyePoses;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_CalcEyePoses(
    head_pose: Posef,
    hmd_to_eye_offsets: *const Vector3f,
    output: *mut Posef,
) {
    // SAFETY: see the contract in `exports`.
    guard((), || {
        unsafe { eye_poses(|| head_pose, hmd_to_eye_offsets, output) };
        Ok(())
    })
}

const _: FnGetEyePoses = ovr_GetEyePoses;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetEyePoses(
    session: Session,
    frame_index: i64,
    latency_marker: Bool,
    hmd_to_eye_offsets: *const Vector3f,
    output: *mut Posef,
    sample_time: *mut f64,
) {
    guard((), || {
        // SAFETY: see the contract in `exports`.
        unsafe {
            let head = || {
                let time = ovr_GetPredictedDisplayTime(session, frame_index);
                ovr_GetTrackingState(session, time, latency_marker)
                    .head
                    .pose
            };
            eye_poses(head, hmd_to_eye_offsets, output);
            if !sample_time.is_null() {
                sample_time.write(now());
            }
        }
        Ok(())
    })
}

/// A copy that the game gives back with one of the release functions, and its length.
fn allocate<T: Copy>(values: &[T]) -> Result<(*const T, i32)> {
    let failed = || OvrError::new(ERROR_MEMORY_ALLOCATION_FAILURE, "no memory for the samples");
    let count = i32::try_from(values.len()).map_err(|_| failed())?;
    // SAFETY: the memory has the size of the values.
    unsafe {
        let memory = CoTaskMemAlloc(size_of_val(values)).cast::<T>();
        if memory.is_null() {
            return Err(failed());
        }
        memory.copy_from_nonoverlapping(values.as_ptr(), values.len());
        Ok((memory, count))
    }
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn read_wav(
    output: *mut AudioChannelData,
    file: *const c_void,
    size: i32,
    channel: i32,
) -> Result<OvrResult> {
    if output.is_null() || file.is_null() || size < 0 {
        return Err(OvrError::new(
            ERROR_INVALID_PARAMETER,
            "ovr_ReadWavFromBuffer: a pointer is NULL or the size is negative",
        ));
    }
    // SAFETY: the caller vouches for the size.
    let file = unsafe { slice::from_raw_parts(file.cast(), size as usize) };
    let (samples, frequency) = wav::read(file, channel).map_err(|code| {
        OvrError::new(
            code,
            "ovr_ReadWavFromBuffer: this is not a WAV file that LibOVR can read",
        )
    })?;
    let (samples, count) = allocate(&samples)?;
    // SAFETY: the caller vouches for the output.
    unsafe {
        output.write(AudioChannelData {
            samples,
            count,
            frequency,
        })
    };
    Ok(SUCCESS)
}

const _: FnReadWavFromBuffer = ovr_ReadWavFromBuffer;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ReadWavFromBuffer(
    output: *mut AudioChannelData,
    file: *const c_void,
    size: i32,
    channel: i32,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { read_wav(output, file, size, channel) })
}

/// # Safety
///
/// See the contract in `exports`.
unsafe fn make_clip(
    output: *mut HapticsClip,
    sound: *const AudioChannelData,
    mode: i32,
) -> Result<OvrResult> {
    // SAFETY: the caller vouches for it.
    let sound = unsafe { sound.as_ref() }.filter(|sound| {
        mode == 0 && sound.frequency >= 1 && sound.count >= 1 && !sound.samples.is_null()
    });
    let Some(sound) = sound.filter(|_| !output.is_null()) else {
        return Err(OvrError::new(
            ERROR_INVALID_PARAMETER,
            "ovr_GenHapticsFromAudioData: a pointer is NULL, the sound is empty or the mode is not 0",
        ));
    };
    // SAFETY: the caller vouches for the count.
    let samples = unsafe { slice::from_raw_parts(sound.samples, sound.count as usize) };
    let (samples, count) = allocate(&wav::haptics(samples, sound.frequency as u32))?;
    // SAFETY: the caller vouches for the output.
    unsafe {
        output.write(HapticsClip {
            samples: samples.cast(),
            count,
        })
    };
    Ok(SUCCESS)
}

const _: FnGenHapticsFromAudioData = ovr_GenHapticsFromAudioData;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GenHapticsFromAudioData(
    output: *mut HapticsClip,
    sound: *const AudioChannelData,
    mode: i32,
) -> OvrResult {
    // SAFETY: see the contract in `exports`.
    guard_result(|| unsafe { make_clip(output, sound, mode) })
}

/// # Safety
///
/// `data` is NULL, or it is empty or was filled by `ovr_ReadWavFromBuffer`.
unsafe fn release_sound(data: *mut c_void) {
    // SAFETY: the caller vouches for it. Freeing NULL does nothing.
    unsafe {
        if let Some(data) = data.cast::<AudioChannelData>().as_mut() {
            CoTaskMemFree(Some(mem::take(data).samples.cast()));
        }
    }
}

const _: FnReleaseAudioChannelData = ovr_ReleaseAudioChannelData;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ReleaseAudioChannelData(data: *mut c_void) {
    // SAFETY: see the contract in `exports`.
    guard((), || {
        unsafe { release_sound(data) };
        Ok(())
    })
}

/// # Safety
///
/// `clip` is NULL, or it is empty or was filled by `ovr_GenHapticsFromAudioData`.
unsafe fn release_clip(clip: *mut c_void) {
    // SAFETY: the caller vouches for it. Freeing NULL does nothing.
    unsafe {
        if let Some(clip) = clip.cast::<HapticsClip>().as_mut() {
            CoTaskMemFree(Some(mem::take(clip).samples));
        }
    }
}

const _: FnReleaseHapticsClip = ovr_ReleaseHapticsClip;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ReleaseHapticsClip(clip: *mut c_void) {
    // SAFETY: see the contract in `exports`.
    guard((), || {
        unsafe { release_clip(clip) };
        Ok(())
    })
}

// Not through the exports: the panic test of `guard` stops all of them in this process.
#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    const AWAY: Posef = Posef {
        position: Vector3f {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        },
        ..Posef::IDENTITY
    };

    fn code(result: Result<OvrResult>) -> OvrResult {
        result.unwrap_or_else(|error| error.code)
    }

    #[test]
    fn flip_works_in_place_and_ignores_null() {
        let mut pose = AWAY;
        let place = &raw mut pose;
        // SAFETY: the pointers are NULL or point to `pose`.
        unsafe {
            flip(ptr::null(), place);
            flip(place, ptr::null_mut());
            assert_eq!((*place).position, AWAY.position);
            flip(place, place);
        }
        assert_eq!(pose.position.x, -1.0);
        assert_eq!(pose.orientation.w, -1.0);
    }

    #[test]
    fn eye_poses_need_both_arrays() {
        let offsets = [-0.03, 0.03].map(|x| Vector3f { x, y: 0.0, z: 0.0 });
        let mut out = [Posef::IDENTITY; 2];
        // SAFETY: the pointers are NULL or point to two entries.
        unsafe {
            eye_poses(|| panic!("asked"), ptr::null(), out.as_mut_ptr());
            eye_poses(|| panic!("asked"), offsets.as_ptr(), ptr::null_mut());
            assert_eq!(out[1].position.x, 0.0);
            eye_poses(|| AWAY, offsets.as_ptr(), out.as_mut_ptr());
        }
        assert_eq!(out.map(|eye| eye.position.x), [0.97, 1.03]);
    }

    /// One channel with 8 bits, 160 samples per second.
    fn file(samples: &[u8]) -> Vec<u8> {
        let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        file.extend(160u32.to_le_bytes());
        file.extend(160u32.to_le_bytes());
        file.extend(b"\x01\0\x08\0data");
        file.extend((samples.len() as u32).to_le_bytes());
        file.extend(samples);
        file
    }

    #[test]
    fn from_a_file_to_a_clip_and_back() {
        let file = file(&[255, 0]);
        let mut sound = AudioChannelData::default();
        let mut clip = HapticsClip::default();
        // SAFETY: every pointer points to its struct, and the sizes are right.
        unsafe {
            let size = file.len() as i32;
            let read = read_wav(&mut sound, file.as_ptr().cast(), size, 0);
            assert_eq!(code(read), SUCCESS);
            assert_eq!((sound.count, sound.frequency), (2, 160));
            assert_eq!(slice::from_raw_parts(sound.samples, 2), [1.0, -1.0]);

            assert_eq!(code(make_clip(&mut clip, &sound, 0)), SUCCESS);
            assert_eq!(clip.count, 4);
            assert_eq!(clip.samples.cast::<[u8; 4]>().read(), [255; 4]);

            for _ in 0..2 {
                // A game may have changed the count.
                sound.count = 1000;
                release_sound((&raw mut sound).cast());
                release_clip((&raw mut clip).cast());
                assert_eq!(sound, AudioChannelData::default());
                assert_eq!(clip, HapticsClip::default());
            }
            release_sound(ptr::null_mut());
            release_clip(ptr::null_mut());
        }
    }

    #[test]
    fn bad_input_of_sounds_and_clips() {
        let file = file(&[1]);
        let bytes = file.as_ptr().cast();
        let sample = 1.0;
        let sound = |count, frequency| AudioChannelData {
            samples: &sample,
            count,
            frequency,
        };
        let mut out = sound(0, 0);
        let mut clip = HapticsClip {
            samples: ptr::null(),
            count: 7,
        };
        // SAFETY: every pointer is NULL or points to its struct, and no size is too large.
        unsafe {
            for result in [
                read_wav(ptr::null_mut(), bytes, 45, 0),
                read_wav(&mut out, ptr::null(), 45, 0),
                read_wav(&mut out, bytes, -1, 0),
                read_wav(&mut out, bytes, 44, 0),
                make_clip(ptr::null_mut(), &sound(1, 1), 0),
                make_clip(&mut clip, ptr::null(), 0),
                make_clip(&mut clip, &sound(1, 1), 1),
                make_clip(&mut clip, &sound(0, 1), 0),
                make_clip(&mut clip, &sound(1, 0), 0),
                make_clip(
                    &mut clip,
                    &AudioChannelData {
                        samples: ptr::null(),
                        ..sound(1, 1)
                    },
                    0,
                ),
            ] {
                assert_eq!(code(result), ERROR_INVALID_PARAMETER);
            }
            let empty = [0u8; 45];
            let result = read_wav(&mut out, empty.as_ptr().cast(), 45, 0);
            assert_eq!(code(result), ERROR_INVALID_OPERATION);
        }
        assert_eq!(clip.count, 7);
    }
}

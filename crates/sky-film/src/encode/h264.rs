//! A safe wrapper around Cisco's OpenH264 (BSD licence), compiled into the app.
//!
//! One encoder codes one group of pictures: a key frame and the frames predicted from it.

use std::os::raw::{c_int, c_void};
use std::ptr::null_mut;

use anyhow::{Result, anyhow, ensure};
use openh264_sys2::{
    API as _, CAMERA_VIDEO_REAL_TIME, DynamicAPI, ENCODER_OPTION_TRACE_LEVEL, HIGH_COMPLEXITY,
    ISVCEncoder, ISVCEncoderVtbl, MEDIUM_COMPLEXITY, PRO_HIGH, RC_OFF_MODE, SEncParamExt,
    SFrameBSInfo, SM_FIXEDSLCNUM_SLICE, SM_SINGLE_SLICE, SSourcePicture, videoFormatI420,
    videoFrameTypeIDR, videoFrameTypeSkip,
};

use super::mp4::Sample;

/// The largest picture OpenH264 takes, long side and short side.
pub(super) const MAX_SIZE: (u32, u32) = (3840, 2160);

#[derive(Clone, Copy, Debug)]
pub(super) struct Config {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    /// Quantiser, 0 to 51. Six steps halve the precision and roughly the size.
    pub qp: u8,
    /// Horizontal strips coded side by side by as many threads. Changes the file slightly, so
    /// it must depend on the picture and never on the machine.
    pub slices: u16,
    /// Search harder for motion.
    pub thorough: bool,
}

/// What a decoder needs before the first picture; stored once in the MP4 header.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ParameterSets {
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

pub(super) struct H264Encoder {
    api: DynamicAPI,
    raw: *mut ISVCEncoder,
    size: (u32, u32),
    pub sets: ParameterSets,
}

// SAFETY: OpenH264 keeps no thread-local state; `&mut self` keeps calls one at a time.
unsafe impl Send for H264Encoder {}

impl H264Encoder {
    pub fn new(config: Config) -> Result<Self> {
        let Config { width, height, .. } = config;
        ensure!(
            width % 2 == 0 && height % 2 == 0 && fits(width, height),
            "The built-in encoder cannot make a {width}×{height} video."
        );
        let api = DynamicAPI::from_source();
        let mut raw: *mut ISVCEncoder = null_mut();
        // SAFETY: the call fills in the pointer, which is checked before use.
        let made = unsafe { api.WelsCreateSVCEncoder(&mut raw) };
        ensure!(made == 0 && !raw.is_null(), "The built-in encoder did not start.");
        // From here `Drop` releases the encoder.
        let this = Self { api, raw, size: (width, height), sets: ParameterSets::default() };

        // SAFETY: `raw` is a live encoder, whose first member is its function table. Every
        // pointer handed over lives until the call returns.
        unsafe {
            let mut quiet: c_int = 0;
            let set = this.table().SetOption.ok_or_else(missing)?;
            set(raw, ENCODER_OPTION_TRACE_LEVEL, (&raw mut quiet).cast::<c_void>());

            let mut p = SEncParamExt::default();
            let defaults = this.table().GetDefaultParams.ok_or_else(missing)?;
            ensure!(defaults(raw, &mut p) == 0, "The built-in encoder has no settings.");
            p.iUsageType = CAMERA_VIDEO_REAL_TIME;
            p.iPicWidth = width as c_int;
            p.iPicHeight = height as c_int;
            p.fMaxFrameRate = config.fps;
            // The same quantiser for every frame: no frame is dropped or starved.
            p.iRCMode = RC_OFF_MODE;
            p.bEnableFrameSkip = false;
            p.bEnableAdaptiveQuant = false;
            p.bEnableBackgroundDetection = false;
            p.bEnableLongTermReference = false;
            p.bEnableDenoise = false;
            p.bEnableSceneChangeDetect = false;
            p.iTemporalLayerNum = 1;
            p.iSpatialLayerNum = 1;
            // Key frames only where a new encoder starts.
            p.uiIntraPeriod = 0;
            p.iEntropyCodingModeFlag = 1;
            p.iComplexityMode = if config.thorough { HIGH_COMPLEXITY } else { MEDIUM_COMPLEXITY };
            p.iMultipleThreadIdc = config.slices.max(1);
            // Would move the borders between strips by how long each took, so that no two runs
            // give the same file.
            p.bUseLoadBalancing = false;
            // 2: smooth block edges except where slices meet, which parallel slices cannot do.
            p.iLoopFilterDisableIdc = if config.slices > 1 { 2 } else { 0 };

            let layer = &mut p.sSpatialLayers[0];
            layer.iVideoWidth = p.iPicWidth;
            layer.iVideoHeight = p.iPicHeight;
            layer.fFrameRate = config.fps;
            layer.iDLayerQp = c_int::from(config.qp.min(51));
            layer.uiProfileIdc = PRO_HIGH;
            if config.slices > 1 {
                layer.sSliceArgument.uiSliceMode = SM_FIXEDSLCNUM_SLICE;
                layer.sSliceArgument.uiSliceNum = u32::from(config.slices);
            } else {
                layer.sSliceArgument.uiSliceMode = SM_SINGLE_SLICE;
                layer.sSliceArgument.uiSliceNum = 1;
            }
            // BT.709 (1), limited range, matching `colour.rs`.
            layer.bVideoSignalTypePresent = true;
            layer.uiVideoFormat = 5;
            layer.bFullRange = false;
            layer.bColorDescriptionPresent = true;
            layer.uiColorPrimaries = 1;
            layer.uiTransferCharacteristics = 1;
            layer.uiColorMatrix = 1;

            let init = this.table().InitializeExt.ok_or_else(missing)?;
            let code = init(raw, &p);
            ensure!(code == 0, "The built-in encoder refused {width}×{height} (code {code}).");
        }
        Ok(this)
    }

    /// SAFETY: `raw` must be a live encoder.
    unsafe fn table(&self) -> &ISVCEncoderVtbl {
        unsafe { &**self.raw }
    }

    /// Codes one 4:2:0 frame, planes packed without gaps.
    pub fn encode(&mut self, yuv: &[u8]) -> Result<Sample> {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        ensure!(yuv.len() == w * h * 3 / 2, "The frame has the wrong size.");
        let (y, colour) = yuv.split_at(w * h);
        let (u, v) = colour.split_at(w * h / 4);
        let picture = SSourcePicture {
            iColorFormat: videoFormatI420 as c_int,
            iStride: [w as c_int, w as c_int / 2, w as c_int / 2, 0],
            // The encoder only reads these, although its interface does not say `const`.
            pData: [y.as_ptr().cast_mut(), u.as_ptr().cast_mut(), v.as_ptr().cast_mut(), null_mut()],
            iPicWidth: w as c_int,
            iPicHeight: h as c_int,
            uiTimeStamp: 0,
            bPsnrY: false,
            bPsnrU: false,
            bPsnrV: false,
        };
        let mut info = SFrameBSInfo::default();
        // SAFETY: the planes outlive the call and have the sizes and strides stated.
        let code = unsafe {
            let encode = self.table().EncodeFrame.ok_or_else(missing)?;
            encode(self.raw, &picture, &mut info)
        };
        ensure!(code == 0, "The built-in encoder failed on a frame (code {code}).");
        ensure!(info.eFrameType != videoFrameTypeSkip, "The built-in encoder skipped a frame.");

        let mut data = Vec::with_capacity(info.iFrameSizeInBytes.max(0) as usize);
        let layers = usize::try_from(info.iLayerNum).unwrap_or(0).min(info.sLayerInfo.len());
        for layer in &info.sLayerInfo[..layers] {
            let count = usize::try_from(layer.iNalCount).unwrap_or(0);
            if count == 0 {
                continue;
            }
            // SAFETY: the encoder owns both buffers until its next call, and the lengths are
            // its own account of what it wrote.
            let (sizes, bytes) = unsafe {
                let sizes = std::slice::from_raw_parts(layer.pNalLengthInByte, count);
                let total = sizes.iter().map(|&n| n.max(0) as usize).sum();
                (sizes, std::slice::from_raw_parts(layer.pBsBuf, total))
            };
            let mut rest = bytes;
            for &n in sizes {
                let (nal, tail) = rest.split_at(n.max(0) as usize);
                rest = tail;
                self.take_nal(nal, &mut data)?;
            }
        }
        Ok(Sample { data, key: info.eFrameType == videoFrameTypeIDR })
    }

    /// MP4 wants each unit behind its length instead of a start code, and the parameter sets
    /// kept apart.
    fn take_nal(&mut self, nal: &[u8], data: &mut Vec<u8>) -> Result<()> {
        let body = nal
            .strip_prefix(&[0, 0, 0, 1])
            .or_else(|| nal.strip_prefix(&[0, 0, 1]))
            .ok_or_else(|| anyhow!("The built-in encoder made a damaged frame."))?;
        match body.first().map(|b| b & 31) {
            Some(7) => self.sets.sps = body.to_vec(),
            Some(8) => self.sets.pps = body.to_vec(),
            Some(_) => {
                data.extend_from_slice(&(body.len() as u32).to_be_bytes());
                data.extend_from_slice(body);
            }
            None => {}
        }
        Ok(())
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        // SAFETY: `raw` is live until here, and nothing uses it afterwards.
        unsafe {
            if let Some(end) = self.table().Uninitialize {
                end(self.raw);
            }
            self.api.WelsDestroySVCEncoder(self.raw);
        }
    }
}

fn missing() -> anyhow::Error {
    anyhow!("The built-in encoder is incomplete.")
}

pub(super) fn fits(width: u32, height: u32) -> bool {
    width.max(height) <= MAX_SIZE.0 && width.min(height) <= MAX_SIZE.1
}

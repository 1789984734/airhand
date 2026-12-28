//! Decode surface -> video processor -> flip-chain back buffer. The reference
//! in the frame leases one slice of MF's texture array until Blt returns.
use std::mem::ManuallyDrop;
use std::sync::{Arc, Weak};

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::{Frame, Pixels, windows::GpuFrame};

pub(super) struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    processor: Option<Processor>,
    failed: Option<Format>,
    background: Option<(Weak<Vec<u8>>, ID3D11Texture2D)>,
}

impl Renderer {
    pub(super) fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            context: unsafe { device.GetImmediateContext()? },
            processor: None,
            failed: None,
            background: None,
        })
    }

    /// True only if the video reached the back buffer without a CPU copy.
    /// A driver that cannot blit this format still displays the *same* frame.
    pub(super) fn draw(&mut self, frame: Frame, target: &ID3D11Texture2D) -> Result<bool> {
        let video = match &frame.pixels {
            Pixels::Gpu(surface) => Some((surface, (0, 0))),
            Pixels::Window(window) => Some((
                &window.video,
                (window.region.left as u32, window.region.top as u32),
            )),
            Pixels::Cpu(_) => None,
        };
        if !matches!(frame.pixels, Pixels::Window(_)) {
            self.background = None;
        }
        if let Some((surface, origin)) = video {
            let format = Format {
                coded: surface.size,
                aperture: surface.aperture(),
                color: surface.color(),
                canvas: (frame.width, frame.height),
                origin,
            };
            if self.failed != Some(format) {
                let background = match &frame.pixels {
                    Pixels::Window(window) => {
                        self.background(&window.background, format.canvas, target)
                    }
                    _ => Ok(()),
                };
                match background.and_then(|()| self.blit(format, surface, target)) {
                    Ok(()) => return Ok(true),
                    Err(e) => {
                        tracing::warn!("D3D11 video processing unavailable, using readback: {e:#}");
                        self.failed = Some(format);
                    }
                }
            }
        }
        let (w, h) = (frame.width, frame.height);
        let readback;
        let rgba = match &frame.pixels {
            // A RIV desktop may still be the decoder's patch base. D3D
            // consumes this slice synchronously; no need to clone its Arc.
            Pixels::Cpu(bytes) => bytes.as_slice(),
            _ => {
                readback = frame.into_rgba()?;
                &readback
            }
        };
        ensure!(
            rgba.len() == w as usize * h as usize * 4,
            "invalid RGBA frame"
        );
        // The caller sized the target from this very frame. Upload is confined
        // to software decoders, composite RIV updates and driver fallback.
        unsafe {
            self.context
                .UpdateSubresource(target, 0, None, rgba.as_ptr().cast(), w * 4, 0);
        }
        Ok(false)
    }

    /// The lossless RIV canvas is decoded on CPU. Upload it only on a new
    /// screen revision, not on every tick of the independent video layer.
    fn background(
        &mut self,
        pixels: &Arc<Vec<u8>>,
        (w, h): (u32, u32),
        target: &ID3D11Texture2D,
    ) -> Result<()> {
        ensure!(
            pixels.len() == w as usize * h as usize * 4,
            "invalid RIV background"
        );
        let key = Arc::downgrade(pixels);
        unsafe {
            if self
                .background
                .as_ref()
                .is_none_or(|(id, _)| !id.ptr_eq(&key))
            {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    ..Default::default()
                };
                let data = D3D11_SUBRESOURCE_DATA {
                    pSysMem: pixels.as_ptr().cast(),
                    SysMemPitch: w * 4,
                    SysMemSlicePitch: 0,
                };
                let mut texture = None;
                self.device
                    .CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
                self.background = Some((key, texture.context("missing RIV background texture")?));
            }
            self.context
                .CopyResource(target, &self.background.as_ref().unwrap().1);
        }
        Ok(())
    }

    fn blit(&mut self, format: Format, surface: &GpuFrame, target: &ID3D11Texture2D) -> Result<()> {
        ensure!(
            unsafe { surface.texture.GetDevice()? } == self.device,
            "different decoder device"
        );
        if self.processor.as_ref().map(|p| p.format) != Some(format) {
            self.processor = Some(Processor::new(self, format)?);
        }
        self.processor.as_ref().unwrap().blit(surface, target)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Format {
    coded: (u32, u32),
    aperture: (u32, u32, u32, u32),
    color: DXGI_COLOR_SPACE_TYPE,
    canvas: (u32, u32),
    origin: (u32, u32),
}

struct Processor {
    format: Format,
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext1,
    types: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

impl Processor {
    fn new(renderer: &Renderer, format: Format) -> Result<Self> {
        let device: ID3D11VideoDevice = renderer.device.cast()?;
        let context: ID3D11VideoContext1 = renderer.context.cast()?;
        let (x, y, w, h) = format.aperture;
        let rate = DXGI_RATIONAL {
            Numerator: 60,
            Denominator: 1,
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: format.coded.0,
            InputHeight: format.coded.1,
            OutputWidth: format.canvas.0,
            OutputHeight: format.canvas.1,
            OutputFrameRate: rate,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let src = RECT {
            left: x as i32,
            top: y as i32,
            right: (x + w) as i32,
            bottom: (y + h) as i32,
        };
        let (left, top) = format.origin;
        ensure!(
            left + w <= format.canvas.0 && top + h <= format.canvas.1,
            "invalid video destination"
        );
        let dst = RECT {
            left: left as i32,
            top: top as i32,
            right: (left + w) as i32,
            bottom: (top + h) as i32,
        };
        unsafe {
            let types = device.CreateVideoProcessorEnumerator(&desc)?;
            let processor = device.CreateVideoProcessor(&types, 0)?;
            context.VideoProcessorSetStreamFrameFormat(&processor, 0, desc.InputFrameFormat);
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&src));
            context.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dst));
            context.VideoProcessorSetOutputTargetRect(&processor, true, Some(&dst));
            context.VideoProcessorSetStreamColorSpace1(&processor, 0, format.color);
            context.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            Ok(Self {
                format,
                device,
                context,
                types,
                processor,
            })
        }
    }

    fn blit(&self, surface: &GpuFrame, target: &ID3D11Texture2D) -> Result<()> {
        let src = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: surface.slice,
                },
            },
        };
        let dst = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        unsafe {
            let (mut input, mut output) = (None, None);
            self.device
                .CreateVideoProcessorInputView(
                    &surface.texture,
                    &self.types,
                    &src,
                    Some(&mut input),
                )
                .context("opening NV12 decoder slice")?;
            self.device
                .CreateVideoProcessorOutputView(target, &self.types, &dst, Some(&mut output))
                .context("opening back buffer")?;
            let output = output.context("missing processor target")?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(input),
                ..Default::default()
            };
            let result = self.context.VideoProcessorBlt(
                &self.processor,
                &output,
                0,
                std::slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            result.context("NV12 to RGB VideoProcessorBlt")
        }
    }
}

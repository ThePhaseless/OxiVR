//! The game's Direct3D 11 device and the picture of the automatic suites.

use oxivr_core::abi::GraphicsLuid;
use windows::Win32::Foundation::{HMODULE, LUID, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext1,
    ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory4,
};
use windows::core::Interface;

pub const WHITE: [f32; 4] = [1.0; 4];
pub const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
pub const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// Adds the failing step to a Windows error; use with `map_err`.
pub fn at(step: &str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("{step}: {e}")
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext1,
    pub adapter_name: String,
    pub luid: LUID,
}

impl Gpu {
    /// Makes a device on the adapter that `ovr_Create` named.
    pub fn new(luid: GraphicsLuid) -> Result<Self, String> {
        let [a, b, c, d, e, f, g, h] = luid.bytes;
        let luid = LUID {
            LowPart: u32::from_ne_bytes([a, b, c, d]),
            HighPart: i32::from_ne_bytes([e, f, g, h]),
        };
        unsafe {
            let factory: IDXGIFactory4 =
                CreateDXGIFactory1().map_err(at("CreateDXGIFactory1 for IDXGIFactory4"))?;
            let adapter: IDXGIAdapter1 = factory
                .EnumAdapterByLuid(luid)
                .map_err(at("EnumAdapterByLuid"))?;
            Self::on(&adapter)
        }
    }

    fn on(adapter: &IDXGIAdapter1) -> Result<Self, String> {
        let mut device: Option<ID3D11Device> = None;
        unsafe {
            let desc = adapter.GetDesc1().map_err(at("IDXGIAdapter1::GetDesc1"))?;
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                Default::default(),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .map_err(at("D3D11CreateDevice"))?;
            let device = device.ok_or("D3D11CreateDevice gave no device")?;
            let context = device
                .GetImmediateContext()
                .and_then(|context| context.cast())
                .map_err(at("ID3D11DeviceContext1"))?;
            let length = desc.Description.iter().position(|&c| c == 0);
            Ok(Self {
                device,
                context,
                adapter_name: String::from_utf16_lossy(
                    &desc.Description[..length.unwrap_or(desc.Description.len())],
                ),
                luid: desc.AdapterLuid,
            })
        }
    }

    /// A view with a NULL description, as many games make it.
    pub fn target_view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView, String> {
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut view))
        }
        .map_err(at("CreateRenderTargetView with a NULL description"))?;
        view.ok_or("CreateRenderTargetView gave no view".into())
    }

    /// Fills a view with one colour, or only a rectangle (left, top, right, bottom) of it.
    pub fn fill(&self, view: &ID3D11RenderTargetView, color: [f32; 4], part: Option<[i32; 4]>) {
        let part = part.map(|[left, top, right, bottom]| {
            [RECT {
                left,
                top,
                right,
                bottom,
            }]
        });
        unsafe {
            self.context
                .ClearView(view, &color, part.as_ref().map(|p| &p[..]));
        }
    }
}

pub fn texture_desc(texture: &ID3D11Texture2D) -> D3D11_TEXTURE2D_DESC {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    desc
}

/// `--probe-gpu`: can Direct3D 11 work here at all? Needs no LibOVR.
pub fn probe() -> i32 {
    match probe_steps() {
        Ok(()) => 0,
        Err(text) => {
            eprintln!("oxivr-testgame: {text}");
            2
        }
    }
}

fn probe_steps() -> Result<(), String> {
    let adapter = unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .map_err(at("CreateDXGIFactory1"))?
            .EnumAdapters1(0)
            .map_err(at("EnumAdapters1(0)"))?
    };
    let desc = unsafe { adapter.GetDesc1() }.map_err(at("IDXGIAdapter1::GetDesc1"))?;
    let LUID { LowPart, HighPart } = desc.AdapterLuid;
    let name = String::from_utf16_lossy(&desc.Description);
    println!(
        "adapter: {}, LUID {HighPart:#x}:{LowPart:#x}",
        name.trim_end_matches('\0')
    );

    let mut luid = GraphicsLuid::default();
    luid.bytes[..4].copy_from_slice(&LowPart.to_ne_bytes());
    luid.bytes[4..].copy_from_slice(&HighPart.to_ne_bytes());
    let gpu = Gpu::new(luid)?;
    println!(
        "Direct3D 11 device: feature level 11_0 on {}",
        gpu.adapter_name
    );
    Ok(())
}

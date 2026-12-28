use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTERADDRESS, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
    D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERADDRESS_RENDER,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
    IDXGIAdapter1, IDXGIDevice, IDXGIFactory1, IDXGIFactory4,
};
use windows::core::Interface;

use super::{create_device, d3d11::device_with, gpu_error};
use crate::config::{AdapterId, AdapterLocation, EncoderChoice};
use crate::error::{EngineError, Result};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AdapterInfo {
    pub id: AdapterId,
    pub name: String,
    pub is_default: bool,
}

fn location(luid: LUID) -> AdapterLocation {
    let fallback = || {
        tracing::debug!(
            ?luid,
            "no PCI address for this graphics card: known by its LUID"
        );
        AdapterLocation::Luid([luid.HighPart as u32, luid.LowPart])
    };
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: luid,
        hAdapter: 0,
    };
    // SAFETY: open is a live in/out descriptor. Only a successful open supplies a handle.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.is_err() {
        return fallback();
    }
    let mut address = D3DKMT_ADAPTERADDRESS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_ADAPTERADDRESS_RENDER,
        pPrivateDriverData: (&raw mut address).cast(),
        PrivateDriverDataSize: size_of_val(&address) as u32,
    };
    // SAFETY: the output buffer matches the query. Close the handle once even on failure.
    let status = unsafe {
        let mut status = D3DKMTQueryAdapterInfo(&mut query);
        if status.is_err() {
            query.Type = KMTQAITYPE_ADAPTERADDRESS;
            status = D3DKMTQueryAdapterInfo(&mut query);
        }
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: open.hAdapter,
        });
        status
    };
    if status.is_ok()
        && address.BusNumber <= 255
        && address.DeviceNumber <= 31
        && address.FunctionNumber <= 7
    {
        AdapterLocation::Pci([
            address.BusNumber,
            address.DeviceNumber,
            address.FunctionNumber,
        ])
    } else {
        fallback()
    }
}

fn id(desc: &DXGI_ADAPTER_DESC1) -> AdapterId {
    AdapterId {
        vendor: desc.VendorId,
        device: desc.DeviceId,
        subsystem: desc.SubSysId,
        location: location(desc.AdapterLuid),
    }
}

pub(crate) fn device_id(device: &ID3D11Device) -> Result<AdapterId> {
    let dxgi = device.cast::<IDXGIDevice>().map_err(gpu_error)?;
    // SAFETY: both queries return owned references or descriptors for the live device.
    let adapter = unsafe { dxgi.GetAdapter() }
        .map_err(gpu_error)?
        .cast::<IDXGIAdapter1>()
        .map_err(gpu_error)?;
    // SAFETY: the adapter belongs to the live D3D11 device.
    let desc = unsafe { adapter.GetDesc1() };
    Ok(id(&desc.map_err(gpu_error)?))
}

fn info(desc: &DXGI_ADAPTER_DESC1) -> Option<AdapterInfo> {
    if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
        return None;
    }
    let end = desc
        .Description
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(desc.Description.len());
    Some(AdapterInfo {
        id: id(desc),
        name: String::from_utf16_lossy(&desc.Description[..end])
            .trim()
            .to_owned(),
        is_default: false,
    })
}

pub(crate) fn adapter_by_luid(luid: LUID) -> Result<Option<AdapterInfo>> {
    // SAFETY: DXGI returns owned interfaces, and every call takes live arguments.
    let (shown, default) = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().map_err(gpu_error)?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(luid).map_err(gpu_error)?;
        let default = factory.EnumAdapters1(0).map_err(gpu_error)?;
        (adapter.GetDesc1(), default.GetDesc1())
    };
    let default = id(&default.map_err(gpu_error)?);
    Ok(info(&shown.map_err(gpu_error)?).map(|card| AdapterInfo {
        is_default: card.id == default,
        ..card
    }))
}

pub(crate) fn card_name(choice: EncoderChoice) -> Option<String> {
    let cards = adapters()
        .inspect_err(|error| tracing::warn!(%error, "name of the graphics card unknown"))
        .ok()?;
    let mut cards = cards.into_iter().map(|(card, _)| card);
    let card = match choice {
        EncoderChoice::Device(id) => cards.find(|card| card.id == id),
        _ => cards.next(),
    };
    card.map(|card| card.name)
}

pub(crate) fn adapters() -> Result<Vec<(AdapterInfo, IDXGIAdapter1)>> {
    // SAFETY: the requested factory interface is provided by DXGI.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(gpu_error)?;
    let mut cards = Vec::new();
    for index in 0.. {
        // SAFETY: DXGI reports the end of enumeration with DXGI_ERROR_NOT_FOUND.
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(gpu_error(error)),
        };
        // SAFETY: the adapter reference is live throughout this query.
        let desc = match unsafe { adapter.GetDesc1() } {
            Ok(desc) => desc,
            Err(error) => {
                tracing::warn!(%error, index, "graphics card without a description left out");
                continue;
            }
        };
        let Some(card) = info(&desc) else { continue };
        // Indirect (virtual) displays can enumerate the same render adapter more than once.
        if !cards
            .iter()
            .any(|(known, _): &(AdapterInfo, _)| known.id == card.id)
        {
            cards.push((card, adapter));
        }
    }
    Ok(cards)
}

pub(crate) fn capture_device(choice: EncoderChoice) -> Result<ID3D11Device> {
    let EncoderChoice::Device(wanted) = choice else {
        return create_device();
    };
    let cards = adapters()?;
    let Some((_, adapter)) = cards.iter().find(|(info, _)| info.id == wanted) else {
        let present: Vec<_> = cards.iter().map(|(info, _)| info).collect();
        tracing::warn!(?wanted, ?present, "the chosen graphics card is missing");
        return Err(EngineError::AdapterUnavailable);
    };
    device_with(Some(adapter), Default::default())
}

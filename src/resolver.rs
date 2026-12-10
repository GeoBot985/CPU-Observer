#[cfg(windows)]
use crate::capture::Sample;

#[derive(Clone, Debug)]
pub struct ResolvedCode {
    pub bytes: Vec<u8>,
    pub source: &'static str,
    pub bitness: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolutionFailure {
    MissingProcessIdentity,
    ModuleNotMapped,
    LiveMemoryUnavailable,
    ImageUnavailable,
    ImageIdentityMismatch,
    AddressOutsideImage,
    UnbackedImageBytes,
    ImageReadFailed,
    DecoderRejected,
}

impl ResolutionFailure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingProcessIdentity => "missing_process_identity",
            Self::ModuleNotMapped => "module_not_mapped_at_sample_time",
            Self::LiveMemoryUnavailable => "live_memory_unavailable",
            Self::ImageUnavailable => "image_unavailable_or_invalid",
            Self::ImageIdentityMismatch => "image_identity_mismatch",
            Self::AddressOutsideImage => "address_outside_mapped_image",
            Self::UnbackedImageBytes => "image_rva_has_no_file_backing",
            Self::ImageReadFailed => "image_file_read_failed",
            Self::DecoderRejected => "decoder_rejected_instruction_bytes",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ModuleRange {
    pub base: u64,
    pub size: u32,
    pub process_generation: Option<u64>,
    pub name: String,
    pub image_path: String,
    pub timestamp: Option<u32>,
    pub checksum: Option<u32>,
    pub loaded_at_raw: Option<i64>,
    pub unloaded_at_raw: Option<i64>,
}

#[cfg(windows)]
pub fn module_valid_for_sample(sample: &Sample, module: &ModuleRange) -> bool {
    module.process_generation == sample.process_generation
        && sample.timestamp_raw != 0
        && module
            .loaded_at_raw
            .is_none_or(|loaded| sample.timestamp_raw >= loaded)
        && module
            .unloaded_at_raw
            .is_none_or(|unloaded| sample.timestamp_raw < unloaded)
        && module.size > 0
        && sample.instruction_pointer >= module.base
        && sample.instruction_pointer < module.base.saturating_add(module.size as u64)
}

#[cfg(windows)]
pub fn process_name(pid: u32) -> String {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    if pid == 0 {
        return "Unknown".into();
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return "Unknown".into();
    }
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len) };
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(handle);
    }
    if ok == 0 || len == 0 {
        return "Unknown".into();
    }
    let path = OsString::from_wide(&path[..len as usize]);
    std::path::Path::new(&path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Unknown".into())
}

#[cfg(windows)]
pub fn process_modules(pid: u32) -> Vec<ModuleRange> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
        TH32CS_SNAPMODULE32,
    };
    if pid == 0 {
        return Vec::new();
    }
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return Vec::new();
    }
    let mut entry = MODULEENTRY32W {
        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut modules = Vec::new();
    let mut ok = unsafe { Module32FirstW(snapshot, &mut entry) };
    while ok != 0 {
        let end = entry
            .szModule
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(entry.szModule.len());
        let name = OsString::from_wide(&entry.szModule[..end])
            .to_string_lossy()
            .into_owned();
        modules.push(ModuleRange {
            base: entry.modBaseAddr as u64,
            size: entry.modBaseSize,
            process_generation: None,
            name,
            image_path: OsString::from_wide(
                &entry.szExePath[..entry
                    .szExePath
                    .iter()
                    .position(|unit| *unit == 0)
                    .unwrap_or(entry.szExePath.len())],
            )
            .to_string_lossy()
            .into_owned(),
            timestamp: None,
            checksum: None,
            loaded_at_raw: None,
            unloaded_at_raw: None,
        });
        ok = unsafe { Module32NextW(snapshot, &mut entry) };
    }
    unsafe {
        CloseHandle(snapshot);
    }
    modules
}

#[cfg(windows)]
pub fn kernel_modules() -> Vec<ModuleRange> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::System::ProcessStatus::{
        EnumDeviceDrivers, GetDeviceDriverBaseNameW, GetDeviceDriverFileNameW,
    };

    let mut needed = 0u32;
    // The initial zero-length call is expected to report the required size through
    // `needed`; its BOOL may be false because the address array is too small.
    unsafe { EnumDeviceDrivers(std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Vec::new();
    }
    let pointer_size = std::mem::size_of::<*mut std::ffi::c_void>();
    let mut bases = vec![std::ptr::null_mut(); (needed as usize).div_ceil(pointer_size)];
    if bases.is_empty()
        || unsafe {
            EnumDeviceDrivers(
                bases.as_mut_ptr(),
                (bases.len() * pointer_size).min(u32::MAX as usize) as u32,
                &mut needed,
            )
        } == 0
    {
        return Vec::new();
    }
    let count = (needed as usize / pointer_size).min(bases.len());
    if count == 0 || bases[..count].iter().all(|base| base.is_null()) {
        // Windows 11 24H2 can succeed but return null bases when SeDebugPrivilege
        // is not enabled; do not manufacture kernel module ranges from those entries.
        return Vec::new();
    }
    let mut modules = Vec::with_capacity(count);
    for base in bases.into_iter().take(count) {
        if base.is_null() {
            continue;
        }
        let mut name = vec![0u16; 1024];
        let name_len =
            unsafe { GetDeviceDriverBaseNameW(base, name.as_mut_ptr(), name.len() as u32) }
                as usize;
        let mut path = vec![0u16; 32768];
        let path_len =
            unsafe { GetDeviceDriverFileNameW(base, path.as_mut_ptr(), path.len() as u32) }
                as usize;
        if name_len == 0 || path_len == 0 {
            continue;
        }
        let name = OsString::from_wide(&name[..name_len.min(name.len())])
            .to_string_lossy()
            .into_owned();
        let path = OsString::from_wide(&path[..path_len.min(path.len())])
            .to_string_lossy()
            .into_owned();
        let image_path = normalize_kernel_image_path(&path);
        let Some(info) = pe_info_from_path(&image_path) else {
            modules.push(ModuleRange {
                base: base as usize as u64,
                size: 0,
                process_generation: None,
                name,
                image_path,
                timestamp: None,
                checksum: None,
                loaded_at_raw: None,
                unloaded_at_raw: None,
            });
            continue;
        };
        modules.push(ModuleRange {
            base: base as usize as u64,
            size: info.size_of_image,
            process_generation: None,
            name,
            image_path,
            timestamp: None,
            checksum: None,
            loaded_at_raw: None,
            unloaded_at_raw: None,
        });
    }
    modules
}

#[cfg(windows)]
pub fn normalize_kernel_image_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("\\SystemRoot\\")
        && let Some(root) = std::env::var_os("SystemRoot")
    {
        return std::path::PathBuf::from(root)
            .join(rest)
            .to_string_lossy()
            .into_owned();
    }
    let path = path.strip_prefix("\\??\\").unwrap_or(path);
    let mappings = dos_device_mappings();
    normalize_device_path(path, &mappings).unwrap_or_else(|| path.to_string())
}

#[cfg(windows)]
fn dos_device_mappings() -> Vec<(String, String)> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;

    ('A'..='Z')
        .filter_map(|drive| {
            let device_name = format!("{drive}:");
            let device: Vec<u16> = OsStr::new(&device_name)
                .encode_wide()
                .chain(Some(0))
                .collect();
            let mut target = vec![0u16; 1024];
            let length = unsafe {
                QueryDosDeviceW(device.as_ptr(), target.as_mut_ptr(), target.len() as u32)
            } as usize;
            if length == 0 {
                return None;
            }
            let end = target[..length.min(target.len())]
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(length.min(target.len()));
            let target = String::from_utf16_lossy(&target[..end]);
            (!target.is_empty()).then_some((device_name, target))
        })
        .collect()
}

#[cfg(windows)]
fn normalize_device_path(path: &str, mappings: &[(String, String)]) -> Option<String> {
    mappings
        .iter()
        .filter_map(|(drive, device)| {
            let rest = path.get(..device.len())?;
            if !rest.eq_ignore_ascii_case(device) {
                return None;
            }
            let suffix = path.get(device.len()..)?;
            if !suffix.is_empty() && !suffix.starts_with('\\') {
                return None;
            }
            Some((device.len(), format!("{drive}{suffix}")))
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, normalized)| normalized)
}

#[cfg(windows)]
pub fn live_instruction_bytes(sample: &Sample) -> Option<ResolvedCode> {
    use windows_sys::Win32::System::{
        Diagnostics::Debug::ReadProcessMemory,
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ},
    };
    if sample.process_id == 0 || sample.instruction_pointer == 0 {
        return None;
    }
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            0,
            sample.process_id,
        )
    };
    if handle.is_null() {
        return None;
    }
    let mut bytes = [0u8; 15];
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            handle,
            sample.instruction_pointer as *const _,
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            &mut read,
        )
    };
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(handle);
    }
    if ok == 0 || read == 0 {
        return None;
    }
    Some(ResolvedCode {
        bytes: bytes[..read].to_vec(),
        source: "Live process memory",
        bitness: 64,
    })
}

#[cfg(windows)]
pub fn resolve_instruction_bytes(
    sample: &Sample,
    modules: &[ModuleRange],
) -> Result<ResolvedCode, ResolutionFailure> {
    let is_kernel = sample.instruction_pointer & (1u64 << 63) != 0;
    if !is_kernel && sample.process_id == 0 {
        return Err(ResolutionFailure::MissingProcessIdentity);
    }
    if !is_kernel
        && sample.process_generation.is_some()
        && !sample.thread_generation.is_some_and(|generation| {
            crate::capture::is_active_thread_lifetime(
                sample.thread_id,
                sample.process_id,
                generation,
            )
        })
    {
        return Err(ResolutionFailure::MissingProcessIdentity);
    }
    let module = modules
        .iter()
        .find(|module| module_valid_for_sample(sample, module));
    let module = module.or_else(|| {
        modules.iter().find(|module| {
            module.base <= sample.instruction_pointer
                && sample.instruction_pointer < module.base.saturating_add(u64::from(module.size))
                && module.loaded_at_raw.is_some_and(|loaded| {
                    sample.timestamp_raw != 0 && sample.timestamp_raw >= loaded
                })
                && module.unloaded_at_raw.is_none_or(|unloaded| {
                    sample.timestamp_raw != 0 && sample.timestamp_raw < unloaded
                })
        })
    });
    let module = module.ok_or(ResolutionFailure::ModuleNotMapped)?;
    if sample.process_generation.is_none() {
        return image_instruction_bytes(sample, module);
    }
    if sample.process_id != 0
        && let Some(generation) = sample.process_generation
        && crate::capture::is_active_process_generation(sample.process_id, generation)
        && crate::capture::is_active_image_mapping(
            sample.process_id,
            generation,
            module.base,
            module.loaded_at_raw,
        )
        && let Some(bitness) = process_bitness(sample.process_id)
        && let Some(mut code) = live_instruction_bytes(sample)
    {
        code.bitness = bitness;
        return Ok(code);
    }
    image_instruction_bytes(sample, module)
}

#[cfg(windows)]
fn process_bitness(pid: u32) -> Option<u32> {
    use windows_sys::Win32::System::Threading::{
        IsWow64Process, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return None;
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut wow64 = 0;
    let success = unsafe { IsWow64Process(process, &mut wow64) };
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(process);
    }
    (success != 0).then_some(if wow64 != 0 { 32 } else { 64 })
}

#[cfg(windows)]
#[derive(Clone, Debug)]
struct PeSection {
    virtual_address: u32,
    virtual_size: u32,
    raw_size: u32,
    raw_offset: u32,
}

#[cfg(windows)]
#[derive(Clone, Debug)]
struct PeInfo {
    machine: u16,
    timestamp: u32,
    checksum: u32,
    size_of_image: u32,
    bitness: u32,
    sections: Vec<PeSection>,
}

#[cfg(windows)]
fn pe_info_from_path(path: &str) -> Option<PeInfo> {
    use std::fs::File;
    let mut file = File::open(path).ok()?;
    parse_pe(&mut file)
}

#[cfg(windows)]
fn parse_pe(reader: &mut (impl std::io::Read + std::io::Seek)) -> Option<PeInfo> {
    use std::io::SeekFrom;
    let mut dos = [0u8; 64];
    reader.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let pe_offset = u32::from_le_bytes(dos[0x3c..0x40].try_into().ok()?) as u64;
    reader.seek(SeekFrom::Start(pe_offset)).ok()?;
    let mut coff = [0u8; 24];
    reader.read_exact(&mut coff).ok()?;
    if &coff[..4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes(coff[4..6].try_into().ok()?);
    let section_count = u16::from_le_bytes(coff[6..8].try_into().ok()?) as usize;
    let timestamp = u32::from_le_bytes(coff[8..12].try_into().ok()?);
    let optional_size = u16::from_le_bytes(coff[20..22].try_into().ok()?) as usize;
    if section_count == 0 || section_count > 96 || !(68..=4096).contains(&optional_size) {
        return None;
    }
    let mut optional = vec![0u8; optional_size];
    reader.read_exact(&mut optional).ok()?;
    let magic = u16::from_le_bytes(optional[..2].try_into().ok()?);
    let bitness = match (machine, magic) {
        (0x014c, 0x010b) => 32,
        (0x8664, 0x020b) => 64,
        _ => return None,
    };
    let size_of_image = u32::from_le_bytes(optional[56..60].try_into().ok()?);
    let checksum = u32::from_le_bytes(optional[64..68].try_into().ok()?);
    if size_of_image == 0 {
        return None;
    }
    let mut sections = Vec::with_capacity(section_count);
    for _ in 0..section_count {
        let mut raw = [0u8; 40];
        reader.read_exact(&mut raw).ok()?;
        sections.push(PeSection {
            virtual_size: u32::from_le_bytes(raw[8..12].try_into().ok()?),
            virtual_address: u32::from_le_bytes(raw[12..16].try_into().ok()?),
            raw_size: u32::from_le_bytes(raw[16..20].try_into().ok()?),
            raw_offset: u32::from_le_bytes(raw[20..24].try_into().ok()?),
        });
    }
    Some(PeInfo {
        machine,
        timestamp,
        checksum,
        size_of_image,
        bitness,
        sections,
    })
}

#[cfg(windows)]
fn file_offset_for_rva(image: &PeInfo, rva: u32) -> Option<u32> {
    let section = image.sections.iter().find(|section| {
        let span = section.virtual_size.max(section.raw_size);
        rva >= section.virtual_address
            && section
                .virtual_address
                .checked_add(span)
                .is_some_and(|end| rva < end)
    })?;
    let delta = rva.checked_sub(section.virtual_address)?;
    if delta >= section.raw_size {
        return None;
    }
    section.raw_offset.checked_add(delta)
}

#[cfg(windows)]
fn image_instruction_bytes(
    sample: &Sample,
    module: &ModuleRange,
) -> Result<ResolvedCode, ResolutionFailure> {
    use std::{
        fs::File,
        io::{Read, Seek, SeekFrom},
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };
    let image = pe_info_from_path(&module.image_path).ok_or(ResolutionFailure::ImageUnavailable)?;
    if image.size_of_image != module.size {
        return Err(ResolutionFailure::ImageIdentityMismatch);
    }
    if let (Some(timestamp), Some(checksum)) = (module.timestamp, module.checksum)
        && timestamp != 0
    {
        if !matches_captured_image_identity(&image, module, timestamp, checksum) {
            return Err(ResolutionFailure::ImageIdentityMismatch);
        }
    } else {
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                0,
                sample.process_id,
            )
        };
        if handle.is_null() {
            return Err(ResolutionFailure::LiveMemoryUnavailable);
        }
        let remote_info = unsafe { remote_pe_identity(handle, module.base) };
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(handle);
        }
        let (machine, timestamp, size_of_image) =
            remote_info.ok_or(ResolutionFailure::LiveMemoryUnavailable)?;
        if machine != image.machine
            || timestamp != image.timestamp
            || size_of_image != image.size_of_image
        {
            return Err(ResolutionFailure::ImageIdentityMismatch);
        }
    }
    let rva = sample
        .instruction_pointer
        .checked_sub(module.base)
        .ok_or(ResolutionFailure::AddressOutsideImage)?;
    let rva = u32::try_from(rva).map_err(|_| ResolutionFailure::AddressOutsideImage)?;
    let section = image
        .sections
        .iter()
        .find(|section| {
            let span = section.virtual_size.max(section.raw_size);
            rva >= section.virtual_address && rva < section.virtual_address.saturating_add(span)
        })
        .ok_or(ResolutionFailure::AddressOutsideImage)?;
    let delta = rva
        .checked_sub(section.virtual_address)
        .ok_or(ResolutionFailure::AddressOutsideImage)?;
    if delta >= section.raw_size {
        return Err(ResolutionFailure::UnbackedImageBytes);
    }
    let available = (section.raw_size - delta).min(15) as usize;
    let mut file =
        File::open(&module.image_path).map_err(|_| ResolutionFailure::ImageReadFailed)?;
    let offset = file_offset_for_rva(&image, rva).ok_or(ResolutionFailure::UnbackedImageBytes)?;
    file.seek(SeekFrom::Start(offset as u64))
        .map_err(|_| ResolutionFailure::ImageReadFailed)?;
    let mut bytes = vec![0u8; available];
    file.read_exact(&mut bytes)
        .map_err(|_| ResolutionFailure::ImageReadFailed)?;
    Ok(ResolvedCode {
        bytes,
        source: "Matching PE image on disk",
        bitness: image.bitness,
    })
}

#[cfg(windows)]
fn matches_captured_image_identity(
    image: &PeInfo,
    module: &ModuleRange,
    timestamp: u32,
    checksum: u32,
) -> bool {
    image.size_of_image == module.size
        && image.timestamp == timestamp
        && image.checksum == checksum
        && module.timestamp == Some(timestamp)
        && module.checksum == Some(checksum)
}

#[cfg(windows)]
unsafe fn remote_pe_identity(
    handle: windows_sys::Win32::Foundation::HANDLE,
    base: u64,
) -> Option<(u16, u32, u32)> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    unsafe fn read(
        handle: windows_sys::Win32::Foundation::HANDLE,
        address: u64,
        length: usize,
    ) -> Option<Vec<u8>> {
        let mut bytes = vec![0u8; length];
        let mut read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                handle,
                address as *const _,
                bytes.as_mut_ptr().cast(),
                length,
                &mut read,
            )
        };
        if ok == 0 || read != length {
            None
        } else {
            Some(bytes)
        }
    }
    let dos = unsafe { read(handle, base, 64)? };
    if &dos[..2] != b"MZ" {
        return None;
    }
    let pe_offset = u32::from_le_bytes(dos[0x3c..0x40].try_into().ok()?) as u64;
    let coff = unsafe { read(handle, base.checked_add(pe_offset)?, 24)? };
    if &coff[..4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes(coff[4..6].try_into().ok()?);
    let timestamp = u32::from_le_bytes(coff[8..12].try_into().ok()?);
    let optional_size = u16::from_le_bytes(coff[20..22].try_into().ok()?) as usize;
    if !(60..=4096).contains(&optional_size) {
        return None;
    }
    let optional = unsafe {
        read(
            handle,
            base.checked_add(pe_offset)?.checked_add(24)?,
            optional_size,
        )?
    };
    let size_of_image = u32::from_le_bytes(optional[56..60].try_into().ok()?);
    Some((machine, timestamp, size_of_image))
}

#[cfg(not(windows))]
pub fn process_name(_pid: u32) -> String {
    "Unknown".into()
}

#[cfg(not(windows))]
pub fn process_modules(_pid: u32) -> Vec<ModuleRange> {
    Vec::new()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn fixture(machine: u16, magic: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x600];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        bytes[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x88..0x8c].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        bytes[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
        let optional = 0x98;
        bytes[optional..optional + 2].copy_from_slice(&magic.to_le_bytes());
        bytes[optional + 56..optional + 60].copy_from_slice(&0x3000u32.to_le_bytes());
        bytes[optional + 64..optional + 68].copy_from_slice(&0x8765_4321u32.to_le_bytes());
        let section = optional + 0xF0;
        bytes[section + 8..section + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[section + 16..section + 20].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[section + 20..section + 24].copy_from_slice(&0x400u32.to_le_bytes());
        bytes
    }

    #[test]
    fn pe_rva_translation_uses_raw_section_offset_and_rejects_unbacked_bytes() {
        let mut file = Cursor::new(fixture(0x8664, 0x020B));
        let info = parse_pe(&mut file).unwrap();
        assert_eq!(info.bitness, 64);
        assert_eq!(info.timestamp, 0x1234_5678);
        assert_eq!(info.checksum, 0x8765_4321);
        assert_eq!(info.size_of_image, 0x3000);
        assert_eq!(file_offset_for_rva(&info, 0x1010), Some(0x410));
        assert_eq!(file_offset_for_rva(&info, 0x11FF), Some(0x5FF));
        assert_eq!(file_offset_for_rva(&info, 0x1200), None);
    }

    #[test]
    fn pe_machine_and_optional_header_select_x86_or_x64_decode_mode() {
        let mut x86 = Cursor::new(fixture(0x014C, 0x010B));
        let mut x64 = Cursor::new(fixture(0x8664, 0x020B));
        assert_eq!(parse_pe(&mut x86).unwrap().bitness, 32);
        assert_eq!(parse_pe(&mut x64).unwrap().bitness, 64);
    }

    #[test]
    fn device_image_paths_map_to_the_matching_dos_drive_prefix() {
        let mappings = vec![
            ("C:".into(), "\\Device\\HarddiskVolume1".into()),
            ("D:".into(), "\\Device\\HarddiskVolume10".into()),
        ];
        assert_eq!(
            normalize_device_path(
                "\\Device\\HarddiskVolume1\\Apps\\cpuobserver_workload.exe",
                &mappings
            ),
            Some("C:\\Apps\\cpuobserver_workload.exe".into())
        );
        assert_eq!(
            normalize_device_path("\\Device\\HarddiskVolume11\\app.exe", &mappings),
            None
        );
    }

    #[test]
    fn image_reconstruction_requires_loaded_timestamp_checksum_and_size_match() {
        let mut file = Cursor::new(fixture(0x8664, 0x020B));
        let image = parse_pe(&mut file).unwrap();
        let module = ModuleRange {
            base: 0x1800_0000,
            size: 0x3000,
            process_generation: Some(1),
            name: "controlled.exe".into(),
            image_path: "controlled.exe".into(),
            timestamp: Some(0x1234_5678),
            checksum: Some(0x8765_4321),
            loaded_at_raw: Some(10),
            unloaded_at_raw: None,
        };
        assert!(matches_captured_image_identity(
            &image,
            &module,
            0x1234_5678,
            0x8765_4321
        ));
        assert!(!matches_captured_image_identity(
            &image,
            &module,
            0xDEAD_BEEF,
            0x8765_4321
        ));
    }

    #[test]
    fn module_mapping_must_match_process_generation_and_load_lifetime() {
        let sample = Sample {
            timestamp_raw: 35,
            instruction_pointer: 0x1800_1010,
            thread_id: 7,
            process_id: 42,
            process_generation: Some(2),
            logical_processor: 0,
            thread_generation: Some(1),
        };
        let module = ModuleRange {
            base: 0x1800_0000,
            size: 0x3000,
            process_generation: Some(1),
            name: "old.dll".into(),
            image_path: "old.dll".into(),
            timestamp: Some(1),
            checksum: Some(1),
            loaded_at_raw: Some(10),
            unloaded_at_raw: Some(30),
        };
        assert!(!module_valid_for_sample(&sample, &module));

        let reloaded = ModuleRange {
            process_generation: Some(2),
            name: "new.dll".into(),
            image_path: "new.dll".into(),
            loaded_at_raw: Some(31),
            unloaded_at_raw: None,
            ..module
        };
        assert!(module_valid_for_sample(&sample, &reloaded));
        assert!(!module_valid_for_sample(
            &Sample {
                timestamp_raw: 30,
                ..sample
            },
            &reloaded
        ));
    }
}

use std::path::Path;

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::sync::atomic::{AtomicU32, Ordering};

#[repr(C)]
#[derive(Clone, Copy)]
struct DropFilesHeader {
    p_files: u32,
    pt_x: i32,
    pt_y: i32,
    f_nc: i32,
    f_wide: i32,
}

pub fn build_dropfiles_hdrop_bytes(path: &Path) -> Vec<u8> {
    let clean = path.to_string_lossy().replace('/', "\\");
    let hdr = DropFilesHeader {
        p_files: std::mem::size_of::<DropFilesHeader>() as u32,
        pt_x: 0,
        pt_y: 0,
        f_nc: 0,
        f_wide: 1,
    };
    #[cfg(windows)]
    let utf16: Vec<u16> = std::ffi::OsStr::new(&clean)
        .encode_wide()
        .chain([0u16, 0u16])
        .collect();
    #[cfg(not(windows))]
    let utf16: Vec<u16> = clean
        .encode_utf16()
        .chain([0u16, 0u16])
        .collect();

    let mut out = Vec::with_capacity(hdr.p_files as usize + utf16.len() * 2);
    out.extend_from_slice(&hdr.p_files.to_le_bytes());
    out.extend_from_slice(&hdr.pt_x.to_le_bytes());
    out.extend_from_slice(&hdr.pt_y.to_le_bytes());
    out.extend_from_slice(&hdr.f_nc.to_le_bytes());
    out.extend_from_slice(&hdr.f_wide.to_le_bytes());
    for unit in utf16 {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

#[cfg(windows)]
mod imp {
    use super::*;

    type Hresult = i32;
    const S_OK: Hresult = 0;
    const S_FALSE: Hresult = 1;
    const E_POINTER: Hresult = -2147467261i32; // 0x80004003
    const E_NOINTERFACE: Hresult = -2147467262i32; // 0x80004002
    const E_NOTIMPL: Hresult = -2147467263i32; // 0x80004001
    const DV_E_FORMATETC: Hresult = -2147221404i32; // 0x80040064
    const OLE_E_ADVISENOTSUPPORTED: Hresult = -2147221501i32; // 0x80040003
    const DRAGDROP_S_DROP: Hresult = 0x00040100;
    const DRAGDROP_S_CANCEL: Hresult = 0x00040101;
    const DRAGDROP_S_USEDEFAULTCURSORS: Hresult = 0x00040102;

    const CF_HDROP: u16 = 15;
    const DVASPECT_CONTENT: u32 = 1;
    const TYMED_HGLOBAL: u32 = 1;
    const DATADIR_GET: u32 = 1;
    const MK_LBUTTON: u32 = 1;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_LINK: u32 = 4;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const GMEM_ZEROINIT: u32 = 0x0040;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const IID_IUNKNOWN: Guid = Guid {
        data1: 0x00000000,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDATAOBJECT: Guid = Guid {
        data1: 0x0000010E,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDROPSOURCE: Guid = Guid {
        data1: 0x00000121,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FormatEtc {
        cf_format: u16,
        ptd: *mut c_void,
        dw_aspect: u32,
        lindex: i32,
        tymed: u32,
    }

    #[repr(C)]
    struct StgMedium {
        tymed: u32,
        h_global: *mut c_void,
        p_unk_for_release: *mut c_void,
    }

    #[repr(C)]
    struct IDataObjectVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_data: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *mut StgMedium) -> Hresult,
        get_data_here: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *mut StgMedium) -> Hresult,
        query_get_data: unsafe extern "system" fn(*mut c_void, *const FormatEtc) -> Hresult,
        get_canonical_format_etc: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *mut FormatEtc) -> Hresult,
        set_data: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *const StgMedium, i32) -> Hresult,
        enum_format_etc: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hresult,
        d_advise: unsafe extern "system" fn(*mut c_void, *const FormatEtc, u32, *mut c_void, *mut u32) -> Hresult,
        d_unadvise: unsafe extern "system" fn(*mut c_void, u32) -> Hresult,
        enum_d_advise: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult,
    }

    #[repr(C)]
    struct FileDataObject {
        vtbl: *const IDataObjectVtbl,
        ref_cnt: AtomicU32,
        payload: Vec<u8>,
    }

    #[repr(C)]
    struct IDropSourceVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        query_continue_drag: unsafe extern "system" fn(*mut c_void, i32, u32) -> Hresult,
        give_feedback: unsafe extern "system" fn(*mut c_void, u32) -> Hresult,
    }

    #[repr(C)]
    struct FileDropSource {
        vtbl: *const IDropSourceVtbl,
        ref_cnt: AtomicU32,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn OleInitialize(pv_reserved: *mut c_void) -> Hresult;
        fn OleUninitialize();
        fn DoDragDrop(
            p_data_obj: *mut c_void,
            p_drop_source: *mut c_void,
            dw_ok_effects: u32,
            pdw_effect: *mut u32,
        ) -> Hresult;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHCreateStdEnumFmtEtc(
            cfmt: u32,
            afmt: *const FormatEtc,
            ppenum_format_etc: *mut *mut c_void,
        ) -> Hresult;
    }

    fn alloc_hglobal(bytes: &[u8]) -> *mut c_void {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len());
            if h.is_null() {
                return std::ptr::null_mut();
            }
            let ptr = GlobalLock(h) as *mut u8;
            if ptr.is_null() {
                GlobalFree(h);
                return std::ptr::null_mut();
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            GlobalUnlock(h);
            h
        }
    }

    fn matches_hdrop(fmt: *const FormatEtc) -> bool {
        if fmt.is_null() {
            return false;
        }
        let f = unsafe { &*fmt };
        f.cf_format == CF_HDROP
            && (f.tymed & TYMED_HGLOBAL) != 0
            && (f.dw_aspect & DVASPECT_CONTENT) != 0
    }

    unsafe extern "system" fn data_qi(
        this: *mut c_void,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> Hresult {
        if ppv.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let g = *riid;
        if g == IID_IUNKNOWN || g == IID_IDATAOBJECT {
            *ppv = this;
            data_add_ref(this);
            S_OK
        } else {
            *ppv = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn data_add_ref(this: *mut c_void) -> u32 {
        let obj = &*(this as *const FileDataObject);
        obj.ref_cnt.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn data_release(this: *mut c_void) -> u32 {
        let obj = &*(this as *const FileDataObject);
        let prev = obj.ref_cnt.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this as *mut FileDataObject));
            0
        } else {
            prev - 1
        }
    }

    unsafe extern "system" fn data_get_data(
        this: *mut c_void,
        fmt: *const FormatEtc,
        med: *mut StgMedium,
    ) -> Hresult {
        if fmt.is_null() || med.is_null() {
            return E_POINTER;
        }
        if !matches_hdrop(fmt) {
            return DV_E_FORMATETC;
        }
        let obj = &*(this as *const FileDataObject);
        let h = alloc_hglobal(&obj.payload);
        if h.is_null() {
            return -2147024882i32; // E_OUTOFMEMORY
        }
        (*med).tymed = TYMED_HGLOBAL;
        (*med).h_global = h;
        (*med).p_unk_for_release = std::ptr::null_mut();
        S_OK
    }

    unsafe extern "system" fn data_get_data_here(
        _this: *mut c_void,
        _fmt: *const FormatEtc,
        _med: *mut StgMedium,
    ) -> Hresult {
        E_NOTIMPL
    }

    unsafe extern "system" fn data_query_get_data(
        _this: *mut c_void,
        fmt: *const FormatEtc,
    ) -> Hresult {
        if matches_hdrop(fmt) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    unsafe extern "system" fn data_get_canonical(
        _this: *mut c_void,
        _in_fmt: *const FormatEtc,
        out_fmt: *mut FormatEtc,
    ) -> Hresult {
        if !out_fmt.is_null() {
            (*out_fmt).ptd = std::ptr::null_mut();
        }
        E_NOTIMPL
    }

    unsafe extern "system" fn data_set_data(
        _this: *mut c_void,
        _fmt: *const FormatEtc,
        _med: *const StgMedium,
        _release: i32,
    ) -> Hresult {
        E_NOTIMPL
    }

    unsafe extern "system" fn data_enum_format_etc(
        _this: *mut c_void,
        dir: u32,
        ppenum: *mut *mut c_void,
    ) -> Hresult {
        if ppenum.is_null() {
            return E_POINTER;
        }
        if dir != DATADIR_GET {
            *ppenum = std::ptr::null_mut();
            return E_NOTIMPL;
        }
        let fmt = FormatEtc {
            cf_format: CF_HDROP,
            ptd: std::ptr::null_mut(),
            dw_aspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL,
        };
        SHCreateStdEnumFmtEtc(1, &fmt, ppenum)
    }

    unsafe extern "system" fn data_d_advise(
        _this: *mut c_void,
        _fmt: *const FormatEtc,
        _advf: u32,
        _sink: *mut c_void,
        _conn: *mut u32,
    ) -> Hresult {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn data_d_unadvise(_this: *mut c_void, _conn: u32) -> Hresult {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn data_enum_d_advise(
        _this: *mut c_void,
        ppenum: *mut *mut c_void,
    ) -> Hresult {
        if !ppenum.is_null() {
            *ppenum = std::ptr::null_mut();
        }
        OLE_E_ADVISENOTSUPPORTED
    }

    static DATA_OBJ_VTBL: IDataObjectVtbl = IDataObjectVtbl {
        query_interface: data_qi,
        add_ref: data_add_ref,
        release: data_release,
        get_data: data_get_data,
        get_data_here: data_get_data_here,
        query_get_data: data_query_get_data,
        get_canonical_format_etc: data_get_canonical,
        set_data: data_set_data,
        enum_format_etc: data_enum_format_etc,
        d_advise: data_d_advise,
        d_unadvise: data_d_unadvise,
        enum_d_advise: data_enum_d_advise,
    };

    unsafe extern "system" fn src_qi(
        this: *mut c_void,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> Hresult {
        if ppv.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let g = *riid;
        if g == IID_IUNKNOWN || g == IID_IDROPSOURCE {
            *ppv = this;
            src_add_ref(this);
            S_OK
        } else {
            *ppv = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn src_add_ref(this: *mut c_void) -> u32 {
        let obj = &*(this as *const FileDropSource);
        obj.ref_cnt.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn src_release(this: *mut c_void) -> u32 {
        let obj = &*(this as *const FileDropSource);
        let prev = obj.ref_cnt.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this as *mut FileDropSource));
            0
        } else {
            prev - 1
        }
    }

    unsafe extern "system" fn src_query_continue_drag(
        _this: *mut c_void,
        escape_pressed: i32,
        key_state: u32,
    ) -> Hresult {
        if escape_pressed != 0 {
            DRAGDROP_S_CANCEL
        } else if (key_state & MK_LBUTTON) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    unsafe extern "system" fn src_give_feedback(_this: *mut c_void, _effect: u32) -> Hresult {
        DRAGDROP_S_USEDEFAULTCURSORS
    }

    static DROP_SRC_VTBL: IDropSourceVtbl = IDropSourceVtbl {
        query_interface: src_qi,
        add_ref: src_add_ref,
        release: src_release,
        query_continue_drag: src_query_continue_drag,
        give_feedback: src_give_feedback,
    };

    pub fn start_native_file_drag(path: &Path) -> Result<(), String> {
        if !path.is_file() {
            return Err("Файл не найден на диске".to_string());
        }
        let payload = super::build_dropfiles_hdrop_bytes(path);
        unsafe {
            let ole_hr = OleInitialize(std::ptr::null_mut());
            let data_ptr = Box::into_raw(Box::new(FileDataObject {
                vtbl: &DATA_OBJ_VTBL,
                ref_cnt: AtomicU32::new(1),
                payload,
            })) as *mut c_void;
            let src_ptr = Box::into_raw(Box::new(FileDropSource {
                vtbl: &DROP_SRC_VTBL,
                ref_cnt: AtomicU32::new(1),
            })) as *mut c_void;

            let mut effect = 0u32;
            let hr = DoDragDrop(data_ptr, src_ptr, DROPEFFECT_COPY | DROPEFFECT_LINK, &mut effect);
            data_release(data_ptr);
            src_release(src_ptr);
            if ole_hr == S_OK || ole_hr == S_FALSE {
                OleUninitialize();
            }
            if hr == DRAGDROP_S_DROP || hr == DRAGDROP_S_CANCEL || hr == S_OK {
                Ok(())
            } else {
                Err(format!("Не удалось начать перетаскивание (0x{hr:08x})"))
            }
        }
    }
}

#[cfg(windows)]
pub use imp::start_native_file_drag;

#[cfg(not(windows))]
pub fn start_native_file_drag(_path: &Path) -> Result<(), String> {
    Err("Перетаскивание поддерживается только на Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropfiles_hdrop_layout_has_wide_header_and_double_nul() {
        let bytes = build_dropfiles_hdrop_bytes(Path::new("C:/Music/track.m4a"));
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 20);
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 1);
        let (chunks, _) = bytes[20..].as_chunks::<2>();
        let wide: Vec<u16> = chunks
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        assert!(wide.ends_with(&[0, 0]));
        let decoded = String::from_utf16_lossy(&wide[..wide.len() - 2]);
        assert_eq!(decoded, r"C:\Music\track.m4a");
    }
}

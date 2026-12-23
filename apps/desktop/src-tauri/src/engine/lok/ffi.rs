//! LibreOfficeKit C API의 함수표(LibreOffice 26.8.3.1 `include/LibreOfficeKit/LibreOfficeKit.h`, MPL-2.0).
//! 부르는 함수만 서명을 적고, 사이의 칸은 자리만 지킨다 — 순서가 곧 계약이다.
//! 표의 `n_size`(바이트)로 실행 중인 판에 그 칸이 있는지 확인하고 부른다.

use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_void};

/// 함수표에 있으나 아직 부르지 않는 칸.
pub type Unused = *const c_void;

pub type Callback = unsafe extern "C" fn(kind: c_int, payload: *const c_char, data: *mut c_void);

#[repr(C)]
pub struct Office {
    pub class: *const OfficeClass,
}

/// `LibreOfficeKitClass`의 앞부분.
#[repr(C)]
pub struct OfficeClass {
    pub n_size: usize,
    pub destroy: Unused,
    pub document_load: Unused,
    pub get_error: Option<unsafe extern "C" fn(*mut Office) -> *mut c_char>,
    pub document_load_with_options:
        Option<unsafe extern "C" fn(*mut Office, *const c_char, *const c_char) -> *mut Document>,
    pub free_error: Option<unsafe extern "C" fn(*mut c_char)>,
    pub register_callback: Unused,
    pub get_filter_types: Unused,
    pub set_optional_features: Option<unsafe extern "C" fn(*mut Office, u64)>,
}

#[repr(C)]
pub struct Document {
    pub class: *const DocumentClass,
}

/// `LibreOfficeKitDocumentClass`의 앞부분(`LOK_USE_UNSTABLE_API` 배치).
#[repr(C)]
pub struct DocumentClass {
    pub n_size: usize,
    pub destroy: Option<unsafe extern "C" fn(*mut Document)>,
    pub save_as: Option<
        unsafe extern "C" fn(*mut Document, *const c_char, *const c_char, *const c_char) -> c_int,
    >,
    pub get_document_type: Option<unsafe extern "C" fn(*mut Document) -> c_int>,
    pub get_parts: Option<unsafe extern "C" fn(*mut Document) -> c_int>,
    pub get_part_page_rectangles: Option<unsafe extern "C" fn(*mut Document) -> *mut c_char>,
    pub get_part: Option<unsafe extern "C" fn(*mut Document) -> c_int>,
    pub set_part: Option<unsafe extern "C" fn(*mut Document, c_int)>,
    pub get_part_name: Option<unsafe extern "C" fn(*mut Document, c_int) -> *mut c_char>,
    pub set_part_mode: Unused,
    pub paint_tile: Option<
        unsafe extern "C" fn(*mut Document, *mut c_uchar, c_int, c_int, c_int, c_int, c_int, c_int),
    >,
    pub get_tile_mode: Option<unsafe extern "C" fn(*mut Document) -> c_int>,
    pub get_document_size: Option<unsafe extern "C" fn(*mut Document, *mut c_long, *mut c_long)>,
    pub initialize_for_rendering: Option<unsafe extern "C" fn(*mut Document, *const c_char)>,
    pub register_callback:
        Option<unsafe extern "C" fn(*mut Document, Option<Callback>, *mut c_void)>,
    pub post_key_event: Option<unsafe extern "C" fn(*mut Document, c_int, c_int, c_int)>,
    pub post_mouse_event:
        Option<unsafe extern "C" fn(*mut Document, c_int, c_int, c_int, c_int, c_int, c_int)>,
    pub post_uno_command:
        Option<unsafe extern "C" fn(*mut Document, *const c_char, *const c_char, bool)>,
    pub set_text_selection: Unused,
    pub get_text_selection:
        Option<unsafe extern "C" fn(*mut Document, *const c_char, *mut *mut c_char) -> *mut c_char>,
    pub paste:
        Option<unsafe extern "C" fn(*mut Document, *const c_char, *const c_char, usize) -> bool>,
    pub set_graphic_selection: Unused,
    pub reset_selection: Unused,
    pub get_command_values:
        Option<unsafe extern "C" fn(*mut Document, *const c_char) -> *mut c_char>,
    pub set_client_zoom: Option<unsafe extern "C" fn(*mut Document, c_int, c_int, c_int, c_int)>,
    pub set_client_visible_area:
        Option<unsafe extern "C" fn(*mut Document, c_int, c_int, c_int, c_int)>,
    pub create_view: Option<unsafe extern "C" fn(*mut Document) -> c_int>,
    pub destroy_view: Option<unsafe extern "C" fn(*mut Document, c_int)>,
    pub set_view: Option<unsafe extern "C" fn(*mut Document, c_int)>,
    pub get_view: Option<unsafe extern "C" fn(*mut Document) -> c_int>,
    pub get_views_count: Unused,
    pub render_font: Unused,
    pub get_part_hash: Unused,
    /// 이 함수로 그린 타일만 기록돼 무효 알림이 온다(`paint_tile`은 기록하지 않는다).
    pub paint_part_tile: Option<
        unsafe extern "C" fn(
            *mut Document,
            *mut c_uchar,
            c_int,
            c_int,
            c_int,
            c_int,
            c_int,
            c_int,
            c_int,
            c_int,
        ),
    >,
    pub get_view_ids: Unused,
    pub set_outline_state: Unused,
    pub paint_window: Unused,
    pub post_window: Unused,
    pub post_window_key_event: Unused,
    pub post_window_mouse_event: Unused,
    pub set_view_language: Unused,
    /// 창 id 0은 문서 창이다(IME 조합 입력).
    pub post_window_ext_text_input_event:
        Option<unsafe extern "C" fn(*mut Document, c_uint, c_int, *const c_char)>,
}

/// `LOK_FEATURE_PART_IN_INVALIDATION_CALLBACK`. 켜지 않으면 무효 알림의 쪽 번호가 `INT_MIN`이라
/// 그린 타일 기록과 맞지 않아 글 문서의 알림이 모두 버려진다.
pub const FEATURE_PART_IN_INVALIDATION: u64 = 1 << 2;

/// `LibreOfficeKitDocumentType`.
pub const DOCTYPE_TEXT: c_int = 0;
pub const DOCTYPE_SPREADSHEET: c_int = 1;
pub const DOCTYPE_PRESENTATION: c_int = 2;

/// `LibreOfficeKitTileMode`: 타일 버퍼의 채널 순서가 BGRA인 값.
pub const TILEMODE_BGRA: c_int = 1;

/// `LibreOfficeKitCallbackType`.
pub const CALLBACK_INVALIDATE_TILES: c_int = 0;
pub const CALLBACK_VISIBLE_CURSOR: c_int = 1;
pub const CALLBACK_TEXT_SELECTION: c_int = 2;
pub const CALLBACK_CURSOR_VISIBLE: c_int = 5;
pub const CALLBACK_GRAPHIC_SELECTION: c_int = 6;
pub const CALLBACK_STATE_CHANGED: c_int = 8;
pub const CALLBACK_SEARCH_NOT_FOUND: c_int = 12;
pub const CALLBACK_DOCUMENT_SIZE_CHANGED: c_int = 13;
pub const CALLBACK_SET_PART: c_int = 14;
pub const CALLBACK_UNO_COMMAND_RESULT: c_int = 16;
pub const CALLBACK_CELL_CURSOR: c_int = 17;

/// `LibreOfficeKitExtTextInputType`.
pub const EXT_TEXTINPUT: c_int = 0;
pub const EXT_TEXTINPUT_END: c_int = 2;

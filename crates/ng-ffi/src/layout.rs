//! Immutable frame layout shared by Rust, C and Swift.

pub const NG_FRAME_MAGIC: u32 = 0x3146474e;

pub const NG_FRAME_LEARNING: u32 = 0x01;
pub const NG_FRAME_CAPTURE_GAP: u32 = 0x02;
pub const NG_FRAME_GEO_FALLBACK: u32 = 0x04;
pub const NG_FRAME_GEO_NONE: u32 = 0x08;
pub const NG_FRAME_SEARCH_ACTIVE: u32 = 0x10;
pub const NG_FRAME_FOCUS_ACTIVE: u32 = 0x20;
pub const NG_FRAME_DEMO: u32 = 0x40;
pub const NG_FRAME_STORE_READ_ONLY: u32 = 0x80;

pub const NG_ARC_NEW: u8 = 0x01;
pub const NG_ARC_CLOSING: u8 = 0x02;
pub const NG_ARC_LOCATION_UNCERTAIN: u8 = 0x04;
pub const NG_ARC_VIA_VPN: u8 = 0x08;
pub const NG_ARC_VIA_PROXY: u8 = 0x10;
pub const NG_ARC_TRACKER: u8 = 0x20;
pub const NG_ARC_SEARCH_MATCH: u8 = 0x40;

pub const NG_NODE_ANYCAST: u8 = 0x01;
pub const NG_NODE_LOCATION_UNCERTAIN: u8 = 0x02;
pub const NG_NODE_TRACKER: u8 = 0x04;
pub const NG_NODE_SEARCH_MATCH: u8 = 0x08;
pub const NG_NODE_NEW: u8 = 0x10;
pub const NG_NODE_CLOSING: u8 = 0x20;
pub const NG_NODE_DBIP: u8 = 0x40;

pub const NG_APP_HIDDEN: u8 = 0x01;
pub const NG_APP_PROVISIONAL: u8 = 0x02;
pub const NG_APP_LOCAL_PROXY: u8 = 0x04;
pub const NG_APP_SYNTHETIC: u8 = 0x08;
pub const NG_APP_COLOR_OVERRIDE: u8 = 0x10;
pub const NG_APP_NEW_APP: u8 = 0x20;
pub const NG_APP_FOCUSED: u8 = 0x40;

pub const NG_STAR_TRACKER: u8 = 0x01;
pub const NG_STAR_NEW: u8 = 0x02;
pub const NG_STAR_SEARCH_MATCH: u8 = 0x04;

pub const NG_WINDOW_LIVE: u8 = 0;
pub const NG_WINDOW_5M: u8 = 1;
pub const NG_WINDOW_1H: u8 = 2;

pub const NG_SRC_CONNECTING: u8 = 0;
pub const NG_SRC_RUNNING: u8 = 1;
pub const NG_SRC_STALLED: u8 = 2;
pub const NG_SRC_DISCONNECTED: u8 = 3;
pub const NG_SRC_VERSION_MISMATCH: u8 = 4;
pub const NG_SRC_UNAUTHORIZED: u8 = 5;
pub const NG_SRC_FINISHED: u8 = 6;
pub const NG_SRC_STOPPED: u8 = 7;

pub const NG_RISK_NONE: u8 = 0;
pub const NG_RISK_LOW: u8 = 1;
pub const NG_RISK_MEDIUM: u8 = 2;
pub const NG_RISK_HIGH: u8 = 3;

pub const NG_NODE_CITY: u8 = 0;
pub const NG_NODE_COUNTRY: u8 = 1;
pub const NG_NODE_GRID: u8 = 2;
pub const NG_NODE_LAN: u8 = 3;
pub const NG_NODE_PROXY: u8 = 4;
pub const NG_NODE_UNKNOWN: u8 = 5;

pub const NG_STAR_DOMAIN: u8 = 0;
pub const NG_STAR_ASN: u8 = 1;
pub const NG_STAR_PREFIX: u8 = 2;
pub const NG_STAR_UNKNOWN: u8 = 3;

pub const NG_PRECISION_CITY: u8 = 0;
pub const NG_PRECISION_COUNTRY: u8 = 1;
pub const NG_PRECISION_CONTINENT: u8 = 2;
pub const NG_PRECISION_UNKNOWN: u8 = 3;

pub const NG_CATEGORY_SYSTEM: u8 = 0;
pub const NG_CATEGORY_APPLE_APP: u8 = 1;
pub const NG_CATEGORY_THIRD_PARTY_APP: u8 = 2;
pub const NG_CATEGORY_COMMAND_LINE: u8 = 3;
pub const NG_CATEGORY_DAEMON: u8 = 4;
pub const NG_CATEGORY_SYNTHETIC: u8 = 5;
pub const NG_CATEGORY_UNKNOWN: u8 = 6;

pub const NG_SIGNING_APPLE_PLATFORM: u8 = 0;
pub const NG_SIGNING_APPLE_OTHER: u8 = 1;
pub const NG_SIGNING_APP_STORE: u8 = 2;
pub const NG_SIGNING_DEVELOPER_ID: u8 = 3;
pub const NG_SIGNING_AD_HOC: u8 = 4;
pub const NG_SIGNING_UNSIGNED: u8 = 5;
pub const NG_SIGNING_INVALID: u8 = 6;
pub const NG_SIGNING_UNKNOWN: u8 = 7;

pub const NG_UI_REGULAR: u8 = 0;
pub const NG_UI_ACCESSORY: u8 = 1;
pub const NG_UI_BACKGROUND: u8 = 2;
pub const NG_UI_UNKNOWN: u8 = 3;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NgStrRef {
    pub off: u32,
    pub len: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NgFrameHeader {
    pub magic: u32,
    pub abi_version: u32,
    pub seq: u64,
    pub engine_time_us: u64,
    pub total_up_bps: f32,
    pub total_down_bps: f32,
    pub home_lat: f32,
    pub home_lon: f32,
    pub home_radius_km: f32,
    pub flags: u32,
    pub hidden_arc_count: u32,
    pub hidden_node_count: u32,
    pub flows_active: u32,
    pub time_window: u8,
    pub source_kind: u8,
    pub source_state: u8,
    pub max_risk: u8,
    pub alert_new_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NgArc {
    pub id: u64,
    pub app_id: u32,
    pub app_slot: u16,
    pub risk: u8,
    pub flags: u8,
    pub node_index: u32,
    pub flows_active: u32,
    pub up_bps: f32,
    pub down_bps: f32,
    pub age_s: f32,
    pub _reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NgNode {
    pub id: u64,
    pub lat: f32,
    pub lon: f32,
    pub up_bps: f32,
    pub down_bps: f32,
    pub flows_active: u32,
    pub kind: u8,
    pub risk: u8,
    pub flags: u8,
    pub precision: u8,
    pub label: NgStrRef,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NgAppSlot {
    pub app_id: u32,
    pub color_index: u16,
    pub risk: u8,
    pub flags: u8,
    pub color_override: u32,
    pub up_bps: f32,
    pub down_bps: f32,
    pub flows_active: u32,
    pub arc_count: u32,
    pub category: u8,
    pub signing: u8,
    pub ui_presence: u8,
    pub privacy: u8,
    pub star_pos: [f32; 3],
    pub display_name: NgStrRef,
    pub group_key: NgStrRef,
    pub icon_path: NgStrRef,
    pub spark: [f32; 60],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NgStarEntity {
    pub id: u64,
    pub pos: [f32; 3],
    pub anchor_lat: f32,
    pub anchor_lon: f32,
    pub up_bps: f32,
    pub down_bps: f32,
    pub kind: u8,
    pub risk: u8,
    pub flags: u8,
    pub _reserved: u8,
    pub label: NgStrRef,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NgStarEdge {
    pub app_slot: u32,
    pub entity_index: u32,
    pub up_bps: f32,
    pub down_bps: f32,
    pub risk: u8,
    pub flags: u8,
    pub _reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NgFrameView {
    pub header: *const NgFrameHeader,
    pub arcs: *const NgArc,
    pub arc_count: u32,
    pub nodes: *const NgNode,
    pub node_count: u32,
    pub apps: *const NgAppSlot,
    pub app_count: u32,
    pub star_entities: *const NgStarEntity,
    pub star_entity_count: u32,
    pub star_edges: *const NgStarEdge,
    pub star_edge_count: u32,
    pub strings: *const u8,
    pub strings_len: u32,
}

const _: () = {
    assert!(size_of::<NgStrRef>() == 8);
    assert!(core::mem::offset_of!(NgStrRef, len) == 4);
    assert!(size_of::<NgFrameHeader>() == 72);
    assert!(core::mem::offset_of!(NgFrameHeader, engine_time_us) == 16);
    assert!(core::mem::offset_of!(NgFrameHeader, flags) == 44);
    assert!(core::mem::offset_of!(NgFrameHeader, time_window) == 60);
    assert!(core::mem::offset_of!(NgFrameHeader, alert_new_count) == 64);
    assert!(size_of::<NgArc>() == 40);
    assert!(core::mem::offset_of!(NgArc, flags) == 15);
    assert!(core::mem::offset_of!(NgArc, node_index) == 16);
    assert!(core::mem::offset_of!(NgArc, age_s) == 32);
    assert!(size_of::<NgNode>() == 40);
    assert!(core::mem::offset_of!(NgNode, kind) == 28);
    assert!(core::mem::offset_of!(NgNode, label) == 32);
    assert!(size_of::<NgAppSlot>() == 308);
    assert!(core::mem::offset_of!(NgAppSlot, color_override) == 8);
    assert!(core::mem::offset_of!(NgAppSlot, star_pos) == 32);
    assert!(core::mem::offset_of!(NgAppSlot, display_name) == 44);
    assert!(core::mem::offset_of!(NgAppSlot, spark) == 68);
    assert!(size_of::<NgStarEntity>() == 48);
    assert!(core::mem::offset_of!(NgStarEntity, kind) == 36);
    assert!(core::mem::offset_of!(NgStarEntity, label) == 40);
    assert!(size_of::<NgStarEdge>() == 20);
    assert!(core::mem::offset_of!(NgStarEdge, risk) == 16);
    #[cfg(target_pointer_width = "64")]
    {
        assert!(size_of::<NgFrameView>() == 104);
        assert!(core::mem::offset_of!(NgFrameView, strings_len) == 96);
    }
};

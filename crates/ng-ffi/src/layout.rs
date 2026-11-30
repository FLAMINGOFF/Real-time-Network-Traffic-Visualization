//! Immutable frame layout shared by Rust, C and Swift.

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
    assert!(size_of::<NgFrameHeader>() == 72);
    assert!(size_of::<NgArc>() == 40);
    assert!(size_of::<NgNode>() == 40);
    assert!(size_of::<NgAppSlot>() == 308);
    assert!(size_of::<NgStarEntity>() == 48);
    assert!(size_of::<NgStarEdge>() == 20);
};

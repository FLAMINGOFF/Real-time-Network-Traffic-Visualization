#ifndef NETGLOBE_CORE_H
#define NETGLOBE_CORE_H

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

#define NG_ABI_VERSION 2

#define NG_PALETTE_SIZE 24

#define NG_SOURCE_HELPER 0

#define NG_SOURCE_DEV_HELPER 1

#define NG_SOURCE_SYNTHETIC 2

#define NG_SOURCE_PCAP_FILE 3

#define NG_SOURCE_TERMINAL 4

#define NG_CFG_REPLAY_REALTIME 1

#define NG_CFG_IN_MEMORY_STORE 2

#define NG_OK 0

#define NG_E_INVALID_ARG 1

#define NG_E_ABI 2

#define NG_E_IO 3

#define NG_E_STORE 4

#define NG_E_STATE 5

#define NG_E_BUSY 6

#define NG_E_UNSUPPORTED 7

#define NG_E_PANIC 8

#define NG_FRAME_MAGIC 826689358

#define NG_FRAME_LEARNING 1

#define NG_FRAME_CAPTURE_GAP 2

#define NG_FRAME_GEO_FALLBACK 4

#define NG_FRAME_GEO_NONE 8

#define NG_FRAME_SEARCH_ACTIVE 16

#define NG_FRAME_FOCUS_ACTIVE 32

#define NG_FRAME_DEMO 64

#define NG_FRAME_STORE_READ_ONLY 128

#define NG_ARC_NEW 1

#define NG_ARC_CLOSING 2

#define NG_ARC_LOCATION_UNCERTAIN 4

#define NG_ARC_VIA_VPN 8

#define NG_ARC_VIA_PROXY 16

#define NG_ARC_TRACKER 32

#define NG_ARC_SEARCH_MATCH 64

#define NG_NODE_ANYCAST 1

#define NG_NODE_LOCATION_UNCERTAIN 2

#define NG_NODE_TRACKER 4

#define NG_NODE_SEARCH_MATCH 8

#define NG_NODE_NEW 16

#define NG_NODE_CLOSING 32

#define NG_NODE_DBIP 64

#define NG_APP_HIDDEN 1

#define NG_APP_PROVISIONAL 2

#define NG_APP_LOCAL_PROXY 4

#define NG_APP_SYNTHETIC 8

#define NG_APP_COLOR_OVERRIDE 16

#define NG_APP_NEW_APP 32

#define NG_APP_FOCUSED 64

#define NG_STAR_TRACKER 1

#define NG_STAR_NEW 2

#define NG_STAR_SEARCH_MATCH 4

#define NG_WINDOW_LIVE 0

#define NG_WINDOW_5M 1

#define NG_WINDOW_1H 2

#define NG_SRC_CONNECTING 0

#define NG_SRC_RUNNING 1

#define NG_SRC_STALLED 2

#define NG_SRC_DISCONNECTED 3

#define NG_SRC_VERSION_MISMATCH 4

#define NG_SRC_UNAUTHORIZED 5

#define NG_SRC_FINISHED 6

#define NG_SRC_STOPPED 7

#define NG_RISK_NONE 0

#define NG_RISK_LOW 1

#define NG_RISK_MEDIUM 2

#define NG_RISK_HIGH 3

#define NG_NODE_CITY 0

#define NG_NODE_COUNTRY 1

#define NG_NODE_GRID 2

#define NG_NODE_LAN 3

#define NG_NODE_PROXY 4

#define NG_NODE_UNKNOWN 5

#define NG_STAR_DOMAIN 0

#define NG_STAR_ASN 1

#define NG_STAR_PREFIX 2

#define NG_STAR_UNKNOWN 3

#define NG_PRECISION_CITY 0

#define NG_PRECISION_COUNTRY 1

#define NG_PRECISION_CONTINENT 2

#define NG_PRECISION_UNKNOWN 3

#define NG_CATEGORY_SYSTEM 0

#define NG_CATEGORY_APPLE_APP 1

#define NG_CATEGORY_THIRD_PARTY_APP 2

#define NG_CATEGORY_COMMAND_LINE 3

#define NG_CATEGORY_DAEMON 4

#define NG_CATEGORY_SYNTHETIC 5

#define NG_CATEGORY_UNKNOWN 6

#define NG_SIGNING_APPLE_PLATFORM 0

#define NG_SIGNING_APPLE_OTHER 1

#define NG_SIGNING_APP_STORE 2

#define NG_SIGNING_DEVELOPER_ID 3

#define NG_SIGNING_AD_HOC 4

#define NG_SIGNING_UNSIGNED 5

#define NG_SIGNING_INVALID 6

#define NG_SIGNING_UNKNOWN 7

#define NG_UI_REGULAR 0

#define NG_UI_ACCESSORY 1

#define NG_UI_BACKGROUND 2

#define NG_UI_UNKNOWN 3

typedef struct NgEngine NgEngine;

typedef struct NgFrame NgFrame;

typedef void (*NgLogFn)(void*, uint8_t, const uint8_t*, size_t);

typedef void (*NgEventFn)(void*, const uint8_t*, size_t);

typedef struct {
  uint32_t struct_size;
  uint32_t source_kind;
  uint32_t flags;
  uint32_t _reserved;
  const char *data_dir;
  const char *resources_dir;
  const char *app_version;
  const char *locale;
  const char *timezone;
  const char *source_arg;
  void *event_ctx;
  NgEventFn on_event;
} NgConfig;

typedef struct {
  uint8_t *ptr;
  size_t len;
  size_t cap;
} NgBuf;

typedef struct {
  uint32_t magic;
  uint32_t abi_version;
  uint64_t seq;
  uint64_t engine_time_us;
  float total_up_bps;
  float total_down_bps;
  float home_lat;
  float home_lon;
  float home_radius_km;
  uint32_t flags;
  uint32_t hidden_arc_count;
  uint32_t hidden_node_count;
  uint32_t flows_active;
  uint8_t time_window;
  uint8_t source_kind;
  uint8_t source_state;
  uint8_t max_risk;
  uint32_t alert_new_count;
} NgFrameHeader;

typedef struct {
  uint64_t id;
  uint32_t app_id;
  uint16_t app_slot;
  uint8_t risk;
  uint8_t flags;
  uint32_t node_index;
  uint32_t flows_active;
  float up_bps;
  float down_bps;
  float age_s;
  uint32_t _reserved;
} NgArc;

typedef struct {
  uint32_t off;
  uint32_t len;
} NgStrRef;

typedef struct {
  uint64_t id;
  float lat;
  float lon;
  float up_bps;
  float down_bps;
  uint32_t flows_active;
  uint8_t kind;
  uint8_t risk;
  uint8_t flags;
  uint8_t precision;
  NgStrRef label;
} NgNode;

typedef struct {
  uint32_t app_id;
  uint16_t color_index;
  uint8_t risk;
  uint8_t flags;
  uint32_t color_override;
  float up_bps;
  float down_bps;
  uint32_t flows_active;
  uint32_t arc_count;
  uint8_t category;
  uint8_t signing;
  uint8_t ui_presence;
  uint8_t privacy;
  float star_pos[3];
  NgStrRef display_name;
  NgStrRef group_key;
  NgStrRef icon_path;
  float spark[60];
} NgAppSlot;

typedef struct {
  uint64_t id;
  float pos[3];
  float anchor_lat;
  float anchor_lon;
  float up_bps;
  float down_bps;
  uint8_t kind;
  uint8_t risk;
  uint8_t flags;
  uint8_t _reserved;
  NgStrRef label;
} NgStarEntity;

typedef struct {
  uint32_t app_slot;
  uint32_t entity_index;
  float up_bps;
  float down_bps;
  uint8_t risk;
  uint8_t flags;
  uint16_t _reserved;
} NgStarEdge;

typedef struct {
  const NgFrameHeader *header;
  const NgArc *arcs;
  uint32_t arc_count;
  const NgNode *nodes;
  uint32_t node_count;
  const NgAppSlot *apps;
  uint32_t app_count;
  const NgStarEntity *star_entities;
  uint32_t star_entity_count;
  const NgStarEdge *star_edges;
  uint32_t star_edge_count;
  const uint8_t *strings;
  uint32_t strings_len;
} NgFrameView;

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

/**
 * Default per-packet capture length used by the helper and foreground tcpdump.
 */
uint32_t ng_capture_default_snaplen(void);

/**
 * Whether this build was configured with a signing team for authenticated helper IPC.
 */
bool ng_helper_team_configured(void);

uint32_t ng_abi_version(void);

const char *ng_build_version(void);

const char *ng_status_name(int32_t code);

void ng_set_log_callback(void *ctx, NgLogFn callback, uint8_t max_level);

int32_t ng_engine_create(const NgConfig *cfg, NgEngine **out);

int32_t ng_engine_start(NgEngine *e);

int32_t ng_engine_stop(NgEngine *e);

void ng_engine_destroy(NgEngine *e);

int32_t ng_engine_query(NgEngine *e, const uint8_t *bytes, size_t len, NgBuf *out);

int32_t ng_engine_command(NgEngine *e, const uint8_t *bytes, size_t len);

void ng_buf_free(NgBuf buf);

const NgFrame *ng_frame_acquire(NgEngine *e, uint64_t after_seq);

NgFrameView ng_frame_view(const NgFrame *frame);

void ng_frame_release(const NgFrame *frame);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* NETGLOBE_CORE_H */

#if defined(__cplusplus)
#  define NG_ABI_ASSERT(condition) static_assert(condition, #condition)
#else
#  define NG_ABI_ASSERT(condition) _Static_assert(condition, #condition)
#endif
NG_ABI_ASSERT(sizeof(NgStrRef) == 8);
NG_ABI_ASSERT(offsetof(NgStrRef, len) == 4);
NG_ABI_ASSERT(sizeof(NgFrameHeader) == 72);
NG_ABI_ASSERT(offsetof(NgFrameHeader, engine_time_us) == 16);
NG_ABI_ASSERT(offsetof(NgFrameHeader, flags) == 44);
NG_ABI_ASSERT(offsetof(NgFrameHeader, time_window) == 60);
NG_ABI_ASSERT(offsetof(NgFrameHeader, alert_new_count) == 64);
NG_ABI_ASSERT(sizeof(NgArc) == 40);
NG_ABI_ASSERT(offsetof(NgArc, flags) == 15);
NG_ABI_ASSERT(offsetof(NgArc, node_index) == 16);
NG_ABI_ASSERT(offsetof(NgArc, age_s) == 32);
NG_ABI_ASSERT(sizeof(NgNode) == 40);
NG_ABI_ASSERT(offsetof(NgNode, kind) == 28);
NG_ABI_ASSERT(offsetof(NgNode, label) == 32);
NG_ABI_ASSERT(sizeof(NgAppSlot) == 308);
NG_ABI_ASSERT(offsetof(NgAppSlot, color_override) == 8);
NG_ABI_ASSERT(offsetof(NgAppSlot, star_pos) == 32);
NG_ABI_ASSERT(offsetof(NgAppSlot, display_name) == 44);
NG_ABI_ASSERT(offsetof(NgAppSlot, spark) == 68);
NG_ABI_ASSERT(sizeof(NgStarEntity) == 48);
NG_ABI_ASSERT(offsetof(NgStarEntity, kind) == 36);
NG_ABI_ASSERT(offsetof(NgStarEntity, label) == 40);
NG_ABI_ASSERT(sizeof(NgStarEdge) == 20);
NG_ABI_ASSERT(offsetof(NgStarEdge, risk) == 16);
#if UINTPTR_MAX == UINT64_MAX
NG_ABI_ASSERT(sizeof(NgFrameView) == 104);
NG_ABI_ASSERT(offsetof(NgFrameView, strings_len) == 96);
NG_ABI_ASSERT(sizeof(NgBuf) == 24);
NG_ABI_ASSERT(sizeof(NgConfig) == 80);
#endif
#undef NG_ABI_ASSERT

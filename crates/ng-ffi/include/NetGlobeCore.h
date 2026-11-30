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

#ifndef NETGLOBE_CORE_H
#define NETGLOBE_CORE_H

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

#define NG_ABI_VERSION 1

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

/**
 * Returns the ABI revision of the linked library.
 */
uint32_t ng_abi_version(void);

/**
 * Returns a borrowed, NUL-terminated build version valid for the process lifetime.
 */
const char *ng_build_version(void);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* NETGLOBE_CORE_H */

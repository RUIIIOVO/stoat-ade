#ifndef STOAT_MOBILE_H
#define STOAT_MOBILE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Strings are UTF-8. Use one owner for each handle. Serialize calls and do not
// drop the handle while a call is in flight. Free each non-NULL reply exactly once.
void *stoat_mobile_new(const char *data_dir, const char *name);
char *stoat_mobile_call(void *core, const char *json);
// Handle account_vault on the same serial worker before processing the next
// command. Free a non-NULL account value exactly once with stoat_mobile_free.
// "load" returns the stored bytes, or success and zero bytes when absent.
char *stoat_mobile_account_value(void *core, uint64_t request);
void stoat_mobile_account_complete(void *core, uint64_t request, bool success,
                                   const uint8_t *bytes, size_t length);
void stoat_mobile_free(char *result);
void stoat_mobile_drop(void *core);

#ifdef __cplusplus
}
#endif
#endif

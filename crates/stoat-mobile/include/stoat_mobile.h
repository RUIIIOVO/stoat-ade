#ifndef STOAT_MOBILE_H
#define STOAT_MOBILE_H

#ifdef __cplusplus
extern "C" {
#endif

// Strings are UTF-8. Use one owner for each handle. Serialize calls and do not
// drop the handle while a call is in flight. Free each non-NULL reply exactly once.
void *stoat_mobile_new(const char *data_dir, const char *name);
char *stoat_mobile_call(void *core, const char *json);
void stoat_mobile_free(char *json);
void stoat_mobile_drop(void *core);

#ifdef __cplusplus
}
#endif
#endif

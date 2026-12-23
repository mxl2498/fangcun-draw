// The C entry points of tracedraw-thumbnailer that the Quick Look
// thumbnail extension calls (#5501, apps/tracedraw-thumbnailer/src/lib.rs).
#include <stddef.h>
#include <stdint.h>

uint8_t *tracedraw_ql_thumbnail(const uint8_t *bytes, size_t len, uint32_t size,
                                uint32_t *width, uint32_t *height);
void tracedraw_ql_free(uint8_t *pixels, uint32_t width, uint32_t height);

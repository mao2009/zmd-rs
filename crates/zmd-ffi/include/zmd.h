/*
 * zmd.h - experimental C ABI for the ZMD reference implementation.
 *
 * ZMD (ZIP Multi Disc) - One Game, One File.
 *
 * This ABI is EXPERIMENTAL in the zmd-rs 0.1.x series and may change.
 *
 * Ownership:
 *   - zmd_archive_open() returns a handle released with zmd_archive_close().
 *   - zmd_entry_open() returns an independent handle released with
 *     zmd_entry_close(). Entry handles remain valid after the archive is
 *     closed.
 *   - char * strings returned by this ABI are allocated by the library and
 *     must be released with zmd_string_free(). zmd_version_string() and
 *     zmd_last_error_message() return borrowed strings: do not free them.
 *
 * Thread safety: a single handle must not be used concurrently from several
 * threads. Different handles may be used concurrently. Error state is
 * thread-local.
 */
#ifndef ZMD_H
#define ZMD_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct zmd_archive zmd_archive;
typedef struct zmd_entry zmd_entry;

typedef enum zmd_status {
    ZMD_OK = 0,
    ZMD_ERR_INVALID_ARGUMENT = 1,
    ZMD_ERR_IO = 2,
    ZMD_ERR_NOT_ZMD = 3,
    ZMD_ERR_UNSUPPORTED_VERSION = 4,
    ZMD_ERR_LIMIT = 5,
    ZMD_ERR_NOT_FOUND = 6,
    ZMD_ERR_UNSAFE_PATH = 7,
    ZMD_ERR_INTEGRITY = 8,
    ZMD_ERR_UNSUPPORTED = 9,
    ZMD_ERR_NOT_SEEKABLE = 10,
    ZMD_ERR_PANIC = 11,
    ZMD_ERR_OTHER = 100
} zmd_status;

/* Library version (borrowed, do not free). */
const char *zmd_version_string(void);

/* Implemented ZMD specification version (borrowed, do not free). */
const char *zmd_spec_version_string(void);

/* Free an owned string returned by this library. NULL is ignored. */
void zmd_string_free(char *ptr);

/* Open a ZMD archive. On failure *out is set to NULL. */
zmd_status zmd_archive_open(const char *path, zmd_archive **out);

/* Close an archive handle. NULL is ignored. */
void zmd_archive_close(zmd_archive *archive);

/* Manifest as JSON (owned; free with zmd_string_free). NULL on error. */
char *zmd_archive_manifest_json(const zmd_archive *archive);

/* Probe information as JSON (owned; free with zmd_string_free). */
char *zmd_archive_probe_json(const zmd_archive *archive);

/* Entry names as a JSON array (owned; free with zmd_string_free). */
char *zmd_archive_entry_names_json(const zmd_archive *archive);

/* Number of media objects. */
size_t zmd_archive_media_count(const zmd_archive *archive);

/* One media object as JSON (owned; free with zmd_string_free). */
char *zmd_archive_media_json(const zmd_archive *archive, size_t index);

/*
 * Open a STORE entry for bounded random access.
 * The handle owns its own file descriptor and stays valid after the archive
 * handle is closed.
 */
zmd_status zmd_entry_open(const zmd_archive *archive, const char *name,
                          zmd_entry **out);

/* Close an entry handle. NULL is ignored. */
void zmd_entry_close(zmd_entry *entry);

/* Entry name (borrowed; valid until the handle is closed). */
const char *zmd_entry_name(const zmd_entry *entry);

/* Entry length in bytes. */
uint64_t zmd_entry_size(const zmd_entry *entry);

/* Read up to len bytes. Returns bytes read, 0 at EOF, or -1 on error. */
intptr_t zmd_entry_read(zmd_entry *entry, void *buf, size_t len);

/* Seek (whence: 0=SET, 1=CUR, 2=END). Returns the new offset or -1. */
int64_t zmd_entry_seek(zmd_entry *entry, int64_t offset, int whence);

/* Last error message for this thread (borrowed; may be NULL). */
const char *zmd_last_error_message(void);

/* Last error code for this thread (ZMD_OK when none). */
zmd_status zmd_last_error_code(void);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* ZMD_H */

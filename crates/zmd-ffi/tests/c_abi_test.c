/*
 * Minimal C ABI smoke test.
 *
 * Usage: c_abi_test <archive.zmd> <entry-name>
 * Build: see scripts/test-c-abi.sh
 */
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "zmd.h"

static void fail(const char *what) {
    const char *message = zmd_last_error_message();
    fprintf(stderr, "FAIL %s: %s\n", what, message ? message : "(no message)");
    exit(1);
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: %s <archive.zmd> <entry-name>\n", argv[0]);
        return 2;
    }

    printf("version: %s\n", zmd_version_string());
    printf("spec:    %s\n", zmd_spec_version_string());

    zmd_archive *archive = NULL;
    if (zmd_archive_open(argv[1], &archive) != ZMD_OK) {
        fail("zmd_archive_open");
    }

    char *probe = zmd_archive_probe_json(archive);
    if (!probe) {
        fail("zmd_archive_probe_json");
    }
    printf("probe:   %s\n", probe);
    zmd_string_free(probe);

    char *manifest = zmd_archive_manifest_json(archive);
    if (!manifest) {
        fail("zmd_archive_manifest_json");
    }
    printf("manifest: %zu bytes\n", strlen(manifest));
    zmd_string_free(manifest);

    size_t media = zmd_archive_media_count(archive);
    printf("media:   %zu\n", media);
    if (media == 0) {
        fail("media count");
    }

    zmd_entry *entry = NULL;
    if (zmd_entry_open(archive, argv[2], &entry) != ZMD_OK) {
        fail("zmd_entry_open");
    }
    uint64_t size = zmd_entry_size(entry);
    printf("entry:   %s (%" PRIu64 " bytes)\n", zmd_entry_name(entry), size);

    unsigned char buffer[2048];
    intptr_t n = zmd_entry_read(entry, buffer, sizeof(buffer));
    if (n < 0) {
        fail("zmd_entry_read");
    }
    printf("read:    %" PRIdPTR " bytes\n", n);

    /* Zero-length read with a NULL buffer must be a safe no-op. */
    if (zmd_entry_read(entry, NULL, 0) != 0) {
        fail("zero-length read");
    }
    /* Negative SEEK_SET must be rejected, not clamped. */
    if (zmd_entry_seek(entry, -5, 0) != -1) {
        fail("negative SEEK_SET accepted");
    }

    if (size > 4096) {
        if (zmd_entry_seek(entry, 4096, 0) != 4096) {
            fail("zmd_entry_seek");
        }
        n = zmd_entry_read(entry, buffer, sizeof(buffer));
        if (n < 0) {
            fail("zmd_entry_read after seek");
        }
        printf("read@4K: %" PRIdPTR " bytes\n", n);
        /* Seeking past the end must fail. */
        if (zmd_entry_seek(entry, (int64_t)size + 1, 0) != -1) {
            fprintf(stderr, "FAIL: seek past end succeeded\n");
            return 1;
        }
    }

    zmd_entry_close(entry);

    /* An entry handle remains valid after the archive is closed. */
    zmd_entry *entry2 = NULL;
    if (zmd_entry_open(archive, argv[2], &entry2) != ZMD_OK) {
        fail("zmd_entry_open second handle");
    }
    zmd_archive_close(archive);
    archive = NULL;
    n = zmd_entry_read(entry2, buffer, sizeof(buffer));
    if (n < 0) {
        fail("zmd_entry_read after archive close");
    }
    printf("read after archive close: %" PRIdPTR " bytes\n", n);
    zmd_entry_close(entry2);

    /* NULL handling. */
    if (zmd_archive_open(NULL, NULL) != ZMD_ERR_INVALID_ARGUMENT) {
        fprintf(stderr, "FAIL: NULL arguments accepted\n");
        return 1;
    }
    if (zmd_archive_media_count(NULL) != 0) {
        fprintf(stderr, "FAIL: NULL archive accepted\n");
        return 1;
    }

    printf("C ABI OK\n");
    return 0;
}

#ifndef SYNC_SAFE_VAULT_H
#define SYNC_SAFE_VAULT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Opaque handle to a local SyncSafeVault content-addressed store. */
typedef struct SsvStoreHandle SsvStoreHandle;

/**
 * Opens or initializes a local SyncSafeVault store at `store_dir` and binds it
 * to `root_path` (creating missing directories automatically).
 *
 * Returns NULL on error; call `ssv_last_error()` for details.
 * Must be freed with `ssv_store_close()`.
 */
SsvStoreHandle *ssv_store_open(const char *store_dir, const char *root_path);

/**
 * Checkpoints `data[0..len]` under `rel_path` using FastCDC + BLAKE3 + zstd
 * atomic content-addressed storage (zero 4 MiB ceiling).
 *
 * Returns a newly allocated UTF-8 snapshot ID string on success (free with
 * `ssv_free_string()`), or NULL on error.
 */
char *ssv_checkpoint_file(SsvStoreHandle *handle,
                          const char *rel_path,
                          const uint8_t *data,
                          size_t len);

/**
 * Atomically restores the latest checkpointed version of `rel_path` to
 * `dest_path`, verifying BLAKE3 integrity before renaming into place.
 *
 * Returns 0 on success, -1 on error (inspect `ssv_last_error()`).
 */
int32_t ssv_restore_latest(SsvStoreHandle *handle,
                           const char *rel_path,
                           const char *dest_path);

/**
 * Returns the last error message on the calling thread, or NULL if no error.
 * The pointer is borrowed until the next FFI call on the same thread; do NOT
 * pass it to `ssv_free_string()`.
 */
const char *ssv_last_error(void);

/** Frees a string returned by `ssv_checkpoint_file()`. Safe on NULL. */
void ssv_free_string(char *ptr);

/** Closes and frees a handle returned by `ssv_store_open()`. Safe on NULL. */
void ssv_store_close(SsvStoreHandle *handle);

#ifdef __cplusplus
}
#endif

#endif /* SYNC_SAFE_VAULT_H */

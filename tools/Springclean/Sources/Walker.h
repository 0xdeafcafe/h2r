#include <fts.h>
#include <sys/stat.h>

// Darwin's physical traversal handles deep trees without following symlinks,
// changing the process working directory, or crossing mounted volumes.
static inline FTS *springclean_open(const char *path, int namesOnly) {
    char *roots[] = {(char *)path, NULL};
    int flags = FTS_PHYSICAL | FTS_NOCHDIR | FTS_XDEV;
    if (namesOnly) flags |= FTS_NOSTAT;
    return fts_open(roots, flags, NULL);
}

static inline const char *springclean_name(FTSENT *entry) { return entry->fts_name; }

#include "eyes_feedback.h"

#include <string.h>
#include <strings.h>

// Parse exactly the wire's unsigned decimal or hexadecimal digits, with
// overflow checked before multiplying. No signs, whitespace or 0x prefix.
static bool number(const char *p, unsigned base, uint64_t *value, const char **end) {
    const char *start = p;
    uint64_t n = 0;
    for (;;) {
        unsigned digit;
        if (*p >= '0' && *p <= '9') digit = (unsigned)(*p - '0');
        else if (*p >= 'a' && *p <= 'f') digit = (unsigned)(*p - 'a') + 10;
        else if (*p >= 'A' && *p <= 'F') digit = (unsigned)(*p - 'A') + 10;
        else break;
        if (digit >= base) break;
        if (n > (UINT64_MAX - digit) / base) return false;
        n = n * base + digit;
        p++;
    }
    if (p == start) return false;
    *value = n;
    *end = p;
    return true;
}

bool eyes_ticket_header(const char *line, uint64_t *ticket) {
    static const char name[] = "x-h2-eyes-ticket:";
    if (strncasecmp(line, name, sizeof(name) - 1) != 0)
        return false;
    const char *p = line + sizeof(name) - 1, *end;
    while (*p == ' ' || *p == '\t') p++;
    uint64_t value;
    if (!number(p, 10, &value, &end)) return false;
    while (*end == ' ' || *end == '\t') end++;
    if (*end) return false;
    *ticket = value;
    return true;
}

bool eyes_chunk_header(const char *line, uint64_t *size, uint64_t *seq,
                       bool *has_seq) {
    const char *p;
    uint64_t length;
    if (!number(line, 16, &length, &p) || (*p && *p != ';')) return false;
    bool found = false;
    uint64_t sequence = 0;
    while (*p) {
        const char *ext = ++p;
        while (*p && *p != ';') p++;
        if ((size_t)(p - ext) >= 4 && strncmp(ext, "seq=", 4) == 0) {
            const char *end;
            if (found || !number(ext + 4, 10, &sequence, &end) || end != p)
                return false;
            found = true;
        }
    }
    *size = length;
    *seq = sequence;
    *has_seq = found;
    return true;
}

#!/usr/bin/env python3
"""Where a thread's time goes at the crossing from lifted code into Rust
hooks, from a macOS `sample` text report.

    python3 scripts/sample-hook-cost.py SAMPLE.txt [--thread guest]

Reads the call tree of one thread (default `guest`) and prints:

- each sample's leaf (self) frame put in a bucket of the hook machinery
  (lock taken under contention, lock taken and released, TLS, the
  runner's dispatch, the hooks crate's entry and chain, cold accesses
  from generated code, the write watch, Halo 1 hook bodies) or "other";
- the guest memory lock's acquisitions (`Memory::lock`) by direct
  caller, split into those that found it held (`LockContention::contended`)
  and those that did not;
- the samples under any Halo 1 hook (`game_h1`, `h1_runtime`).

The note docs/hooking/hooks/notes/2026-12-05-hook-entry-cost.md reads its
tables from this script.
"""
import collections
import re
import sys

BUCKETS = [
    ('lock wait (contended)', r'__psynch_mutexwait|_pthread_mutex_firstfit_lock_(slow|wait)|LockContention9contended|Timespec3now'),
    ('lock take/release', r'Memory4lock|MemoryGuard|pthread_mutex_(try)?lock$|pthread_mutex_unlock|psynch_mutexdrop|firstfit_unlock|firstfit_wake|DYLD-STUB\$\$pthread_mutex|cthread_yield|swtch_pri'),
    ('TLS', r'_tlv_get_addr|tlv_bootstrap'),
    ('runner dispatch', r'7handler18execute_dispatched|6runner4step|Runner9run_inner|ExecCtx17push_continuation|ExecCtx11call_inline|6direct9host_call|h2rt_thunk|resolve_with_generation|check_execute|is_original|OriginalHandler6invoke|ExecCtx7measure|call_guest'),
    ('hooks entry and chain', r'5hooks5entry|5hooks7install|RtMem|guest_layout5entry.*Cx3new|guest_layout5entry4poll|5hooks4tick|implement_tick|5hooks7arg_u32|arg_u32'),
    ('cold access from C', r'h2_access_cold|h2abi_v1|7runtime3ffi4read|7runtime3ffi5write'),
    ('write watch', r'5watch'),
    ('Halo 1 hook body', r'game_h1|h1_runtime'),
]
H1 = re.compile(r'game_h1|h1_runtime')
NODE = re.compile(r'^([\s+!:|]*?)(\d+) (.*?)  \(in ([^)]*)\)')


def tree(path, thread):
    lines = open(path, encoding='utf-8', errors='replace').read().split('\n')
    head = re.compile(r'^\s+(\d+) Thread_\S+:?\s*' + re.escape(thread) + r'\s*$')
    start = next((i for i, l in enumerate(lines) if head.match(l)), None)
    if start is None:
        sys.exit(f'no thread named {thread!r} in {path}')
    total = int(lines[start].split()[0])
    nodes = []
    for l in lines[start + 1:]:
        if re.match(r'^\s+\d+ Thread_', l) or not l.strip():
            break
        m = NODE.match(l)
        if m:
            nodes.append((len(m.group(1)), int(m.group(2)), m.group(3).strip()))
    return total, nodes


def main():
    args = sys.argv[1:]
    thread = 'guest'
    if '--thread' in args:
        i = args.index('--thread')
        thread = args[i + 1]
        del args[i:i + 2]
    if len(args) != 1:
        sys.exit(__doc__)
    total, nodes = tree(args[0], thread)
    buckets = collections.Counter()
    h1 = 0
    locks = collections.Counter()
    stack = []
    n = len(nodes)
    for idx, (d, c, s) in enumerate(nodes):
        while stack and stack[-1][0] >= d:
            stack.pop()
        parent = stack[-1][1] if stack else ''
        stack.append((d, s))
        j, child, below = idx + 1, None, 0
        contended = 0
        while j < n and nodes[j][0] > d:
            if child is None:
                child = nodes[j][0]
            if nodes[j][0] == child:
                below += nodes[j][1]
                if 'LockContention9contended' in nodes[j][2]:
                    contended += nodes[j][1]
            j += 1
        if re.search(r'Memory4lock$', s):
            locks[(parent, 'held')] += contended
            locks[(parent, 'free')] += c - contended
        own = c - below
        if own <= 0:
            continue
        name = next((b for b, p in BUCKETS if re.search(p, s)), None)
        if name is None and re.search(r'pthread|psynch|ulock', s):
            name = 'lock take/release'
        buckets[name or 'other'] += own
        if any(H1.search(x[1]) for x in stack):
            h1 += own
    print(f'{thread}: {total} samples')
    print('\nself samples by bucket')
    for name, v in buckets.most_common():
        print(f'{v:6d} {100 * v / total:5.1f}%  {name}')
    print(f'{h1:6d} {100 * h1 / total:5.1f}%  under a Halo 1 hook (inclusive)')
    print('\nMemory::lock by direct caller: found held / found free')
    callers = collections.Counter()
    for (p, _), v in locks.items():
        callers[p] += v
    for p, v in callers.most_common(15):
        print(f'{locks[(p, "held")]:6d} {locks[(p, "free")]:6d}  {p[:150]}')


if __name__ == '__main__':
    main()

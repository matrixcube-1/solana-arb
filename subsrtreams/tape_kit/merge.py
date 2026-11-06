#!/usr/bin/env python3
"""K-way merge of chunk tapes by @block — each chunk is block-sorted,
merge emits a single block-sorted JSONL.gz (duplicates across chunks
impossible: disjoint account sets)."""
import gzip, heapq, json, sys

def stream(path):
    f = gzip.open(path, 'rt')
    try:
        for line in f:
            try:
                d = json.loads(line)
                yield d.get('@block', 0), line
            except json.JSONDecodeError:
                continue
    except EOFError:
        pass  # writer still appending: stop at last complete member
    f.close()

def main(out, *ins):
    its = [stream(p) for p in ins]
    n = 0; last = -1; out_of_order = 0
    with gzip.open(out, 'wt', compresslevel=6) as g:
        for blk, line in heapq.merge(*its, key=lambda t: t[0]):
            if blk < last: out_of_order += 1
            last = max(last, blk)
            g.write(line); n += 1
    print(f'merged {n} lines -> {out} (out_of_order={out_of_order}, last={last})')

if __name__ == '__main__':
    main(sys.argv[1], *sys.argv[2:])

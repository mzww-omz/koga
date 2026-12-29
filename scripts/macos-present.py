"""Analyze KOGA_PROFILE=1 records. Times are Core Animation host seconds."""
from collections import Counter
import sys


def report(path):
    records = {kind: {} for kind in ("input", "submit", "gpu", "present")}
    counts = Counter()
    with open(path) as trace:
        for line in trace:
            fields = line.split()
            if not fields:
                continue
            kind = fields[0]
            if kind in records:
                seq = int(fields[1])
                if seq in records[kind]:
                    raise ValueError(f"duplicate {kind} {seq}")
                records[kind][seq] = fields[2:]
            elif kind in ("aborted", "unavailable"):
                counts[kind] += 1
    inputs = records["input"]
    assigned = set()
    samples = []
    for seq, data in records["submit"].items():
        drawable, first, last = map(int, data[:3])
        model, acquire, ready, submit = map(float, data[3:])
        events = range(first, last + 1) if first else ()
        for event in events:
            if event not in inputs or event in assigned:
                raise ValueError(f"invalid input assignment {event}")
            assigned.add(event)
        if first:
            counts["coalesced_inputs"] += last - first
        gpu = records["gpu"].get(seq)
        present = records["present"].get(seq)
        if not gpu:
            counts["missing_gpu"] += 1
        if not present:
            counts["missing_present_callback"] += 1
            continue
        if int(present[0]) != drawable:
            raise ValueError(f"drawable mismatch for frame {seq}")
        visible = float(present[1])
        if not visible:
            counts["zero_present_time"] += 1
            continue
        counts["displayed"] += 1
        if not gpu or not first:
            continue
        _, begin, end = map(float, gpu)
        start = float(inputs[first][0])
        if not start <= model <= acquire <= ready <= submit <= begin <= end <= visible:
            counts["invalid_order"] += 1
            continue
        samples.append([1000 * x for x in (
            model - start, acquire - model, ready - acquire, submit - ready,
            begin - submit, end - begin, visible - end, visible - start
        )])
    print(path, "inputs", len(inputs), "unassigned", len(inputs) - len(assigned),
          "submitted", len(records["submit"]), "timed", len(samples), dict(counts))
    if not samples:
        return
    print("milliseconds p50 p95 p99 max")
    labels = ("dispatch to model", "model", "acquire", "encode", "queue", "GPU",
              "GPU end to display", "dispatch to display")
    for label, values in zip(labels, zip(*samples)):
        ordered = sorted(values)
        quantiles = [ordered[(len(values) * p + 99) // 100 - 1] for p in (50, 95, 99)]
        print(label, *(round(v, 3) for v in (*quantiles, max(values))))


if __name__ == "__main__":
    for filename in sys.argv[1:]:
        report(filename)

"""Summarize a controlled KOGA_PROFILE=1 session by Metal drawable ID."""
import statistics
import sys


def report(path):
    completed = {}
    presented = {}
    with open(path) as trace:
        for line in trace:
            if line.startswith(("gpu ", "present ")):
                kind, identity, *times = line.split()
                table = completed if kind == "gpu" else presented
                table[identity] = list(map(float, times))
    samples = []
    missing = 0
    for identity, (start, model, acquire, visible) in presented.items():
        if not start:
            continue
        if not visible or identity not in completed:
            missing += 1
            continue
        submit, gpu_start, gpu_end = completed[identity]
        samples.append([1000 * elapsed for elapsed in (
            model - start, acquire - model, submit - acquire,
            gpu_start - submit, gpu_end - gpu_start, visible - gpu_end,
            visible - start
        )])
    print(path, len(samples), "presented input frames,", missing, "without usable timestamps")
    if not samples:
        return
    print("milliseconds p50 p95 p99 max")
    labels = ("dispatch to model", "model", "acquire and encode", "GPU queue",
              "GPU execution", "GPU end to display", "dispatch to display")
    for label, values in zip(labels, zip(*samples)):
        ordered = sorted(values)
        quantiles = [ordered[(len(values) * p + 99) // 100 - 1] for p in (50, 95, 99)]
        print(label, *(round(v, 3) for v in (*quantiles, max(values))))


if __name__ == "__main__":
    for filename in sys.argv[1:]:
        report(filename)

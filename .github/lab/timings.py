import glob, json, re, sys
f = sorted(glob.glob(sys.argv[1] + "/cargo-timings/cargo-timing-*.html"))[-1]
s = open(f).read()
units = json.loads(re.search(r"const UNIT_DATA = (\[.*?\n?\]);", s, re.S)[1])
print("TOTAL", max(u["start"] + u["duration"] for u in units), "s", len(units), "units, cpu-ish", sum(u["duration"] for u in units))
for u in sorted(units, key=lambda u: -u["duration"])[:45]:
    print(f"{u['duration']:7.1f}s start {u['start']:7.1f} {u['name']} {u['version']}{u['target']}")

"""Log single child process metrics on Linux without requiring GNU time."""
import resource
import subprocess
import sys
import time

start = time.perf_counter()
result = subprocess.run(sys.argv[1:])
wall = time.perf_counter() - start
usage = resource.getrusage(resource.RUSAGE_CHILDREN)
cpu = usage.ru_utime + usage.ru_stime
print(
    f"wall_s={wall:.4f} user_s={usage.ru_utime:.3f} sys_s={usage.ru_stime:.3f} "
    f"max_rss_KiB={usage.ru_maxrss} pct_cpu={100 * cpu / wall:.2f}",
    file=sys.stderr,
)
sys.exit(result.returncode)

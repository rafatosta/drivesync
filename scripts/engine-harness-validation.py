#!/usr/bin/env python3
"""Finite item-9 campaign; run only inside the documented GNOME SDK shell."""
import argparse
import datetime
import hashlib
import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASE = ROOT / '_build/item9-validation'


def write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix('.tmp')
    temporary.write_text(json.dumps(value, indent=2) + '\n')
    temporary.replace(path)


def available():
    memory = dict(line.split(':', 1) for line in pathlib.Path('/proc/meminfo').read_text().splitlines())
    return int(memory['MemAvailable'].split()[0]) * 1024


def temperatures():
    readings = {}
    for path in pathlib.Path('/sys/class/thermal').glob('thermal_zone*/temp'):
        try:
            readings[(path.parent / 'type').read_text().strip()] = int(path.read_text())
        except (OSError, ValueError):
            pass
    return readings


def sample(load_pids=()):
    """PSS avoids counting shared pages as independent allocations."""
    rows = []
    parents = {}
    for stat in pathlib.Path('/proc').glob('[0-9]*/stat'):
        try:
            data = stat.read_text(); parents[int(stat.parent.name)] = int(data[data.rfind(')')+2:].split()[1])
        except (OSError, ValueError):
            pass
    owned = {os.getpid()}
    while True:
        expanded = owned | {pid for pid, parent in parents.items() if parent in owned}
        if expanded == owned:
            break
        owned = expanded
    for path in pathlib.Path('/proc').glob('[0-9]*/stat'):
        try:
            text = path.read_text(); fields = text[text.rfind(')') + 2:].split()
            if int(path.parent.name) not in owned:
                continue
            proc = path.parent
            status = dict(line.split(':', 1) for line in (proc / 'status').read_text().splitlines())
            pss = None
            try:
                rollup = dict(line.split(':', 1) for line in (proc / 'smaps_rollup').read_text().splitlines()[1:])
                pss = int(rollup['Pss'].split()[0])
            except (OSError, ValueError, KeyError):
                pass
            command = (proc/'comm').read_text().strip()
            sockets = sum(os.readlink(fd).startswith('socket:') for fd in (proc/'fd').iterdir())
            counters = dict(line.split(':',1) for line in (proc/'io').read_text().splitlines())
            rows.append(dict(pid=int(proc.name), parent=int(fields[1]), role=('load' if int(proc.name) in load_pids else 'native' if command.startswith('drivesync_engin') else 'supervisor'), command=command, sockets=sockets, io={key:int(value) for key,value in counters.items()}, cpu_ticks=int(fields[11])+int(fields[12]),
                             rss_kib=int(status['VmRSS'].split()[0]) if 'VmRSS' in status else 0,
                             pss_kib=pss, threads=int(status['Threads']),
                             fds=len(list((proc/'fd').iterdir()))))
        except (OSError, ValueError, KeyError):
            continue
    return rows


def load(kind, deadline, directory):
    def stop(*_):
        raise SystemExit(0)
    signal.signal(signal.SIGTERM, stop)
    block = b'item9-disposable-block\0' * 24000
    path = directory / f'load-{os.getpid()}'
    try:
        while time.monotonic() < deadline:
            cycle_started = time.monotonic()
            if kind == 'cpu':
                hashlib.sha256(block).digest()
            else:
                with path.open('wb') as stream:
                    for _ in range(128):
                        stream.write(block)
                    stream.flush(); os.fsync(stream.fileno())
                with path.open('rb') as stream:
                    while stream.read(1024*1024):
                        pass
                for index in range(64):
                    small = directory / f'small-{os.getpid()}-{index}'
                    small.write_bytes(block[:128]); small.unlink()
                # Bound write volume as well as the temporary file's maximum size.
                time.sleep(max(0, 1 - (time.monotonic() - cycle_started)))
    finally:
        path.unlink(missing_ok=True)


def main():
    def interrupt(*_):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, interrupt)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--phase', choices=['repeated', 'parallelism', 'cpu-load', 'io-load', 'combined-load', 'final'], required=True)
    parser.add_argument("--suite", action="append", choices=["regular", "extended", "complete"], help="Explicitly restrict the phase to affected suites")
    args = parser.parse_args()
    BASE.mkdir(parents=True, exist_ok=True)
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime('%Y%m%dT%H%M%S')
    directory = BASE / args.phase / stamp; directory.mkdir(parents=True)
    cpus = len(os.sched_getaffinity(0))
    environment = dict(commit=subprocess.check_output(['git','rev-parse','HEAD'], text=True).strip(),
                       cpus=cpus, mem_available=available(), disk_free=shutil.disk_usage(ROOT).free,
                       sdk=os.environ.get('FLATPAK_ID'), limits=dict(memory_floor_gib=2,disk_floor_gib=10,
                       io_write_bytes_per_second_ceiling=68*1024*1024,phase_seconds=3600,cpu_temperature_ceiling_millicelsius=95000,io_bytes=256*1024*1024,io_files=65),
                       source_sha256=hashlib.sha256((ROOT/'scripts/engine-harness.py').read_bytes()).hexdigest())
    write(directory/'environment.json', environment)
    if args.phase == 'repeated':
        matrix=[('regular',1,10,0,False),('regular',8,50,0,False),('extended',8,10,0,False),('complete',1,3,0,False),('complete',8,20,0,False)]
    elif args.phase == 'parallelism':
        matrix=[(suite,n,reps,0,False) for n in sorted({2,4,cpus,cpus+4}-{1,8}) for suite,reps in [('regular',5),('complete',3)]]
    elif args.phase == 'cpu-load':
        matrix=[(suite,8,reps,workers,False) for workers in [cpus//2,cpus-2,cpus] for suite,reps in [('regular',10),('complete',5)]]
    elif args.phase in {'io-load','combined-load'}:
        matrix=[(suite,8,reps,cpus//2 if args.phase=='combined-load' else 0,True) for suite,reps in [('regular',10),('complete',5)]]
    else:
        matrix=[('regular',8,1,0,False),('extended',8,1,0,False),('complete',1,1,0,False),('complete',8,1,0,False)]
    if args.suite:
        matrix = [entry for entry in matrix if entry[0] in args.suite]
    results=[]; phase_start=time.monotonic()
    for suite,threads,repetitions,workers,io in matrix:
        for repetition in range(repetitions):
            if available()<2*1024**3 or shutil.disk_usage(ROOT).free<10*1024**3 or time.monotonic()-phase_start>3600:
                raise RuntimeError('Operational limit reached; phase incomplete')
            ident=f'{suite}-t{threads}-cpu{workers}-io{int(io)}-{repetition:03}'
            target=directory/ident; target.mkdir()
            helpers=[]; start=time.monotonic(); samples=[]
            with tempfile.TemporaryDirectory(prefix='item9-',dir=BASE) as scratch:
                scratch=pathlib.Path(scratch); tmp=scratch/'scenarios'; tmp.mkdir()
                child = None
                try:
                    for _ in range(workers):
                        helpers.append(subprocess.Popen([sys.executable,__file__,'--worker','cpu',str(start+900),str(scratch)]))
                    if io:
                        helpers.append(subprocess.Popen([sys.executable,__file__,'--worker','io',str(start+900),str(scratch)]))
                    env=os.environ.copy(); env['TMPDIR']=str(tmp)
                    child = None
                    with (target/'console.log').open('w') as log:
                        child=subprocess.Popen([sys.executable,str(ROOT/'scripts/engine-harness.py'),suite,'--threads',str(threads),'--output',str(target/'result.json')],stdout=log,stderr=subprocess.STDOUT,env=env)
                        while child.poll() is None:
                            observation = dict(elapsed=time.monotonic()-start, processes=sample([helper.pid for helper in helpers]), temperatures=temperatures(), loadavg=os.getloadavg(), mem_available=available(), cpu=pathlib.Path('/proc/stat').read_text().splitlines()[0], io=pathlib.Path('/proc/diskstats').read_text())
                            samples.append(observation)
                            with (target/'resources.jsonl').open('a') as resource_log:
                                resource_log.write(json.dumps(observation)+'\n')
                            if available()<2*1024**3 or observation['temperatures'].get('x86_pkg_temp',0)>=95000:
                                child.terminate(); child.wait(); raise RuntimeError('Memory or thermal safety ceiling; phase incomplete')
                            time.sleep(0.5)
                    residual=list(tmp.iterdir())
                    storage = {}
                    for path in tmp.rglob('*') if tmp.exists() else []:
                        if path.is_file():
                            storage[str(path.relative_to(tmp))] = path.stat().st_size
                    write(target/'storage.json',storage)
                    if residual:
                        shutil.move(str(tmp),str(target/'retained-scenarios'))
                    row=dict(id=ident, suite=suite, threads=threads,cpu_workers=workers,io=io,returncode=child.returncode,wall_seconds=time.monotonic()-start,residual_directories=len(residual),path=str(target),finished_utc=datetime.datetime.now(datetime.timezone.utc).isoformat())
                    if (target/'result.json').exists():
                        row['native']=json.loads((target/'result.json').read_text())
                        row['started_utc']=row['native']['results'][0]['started_utc']
                    results.append(row);write(directory/'results.json',results);write(target/'resources.json',samples)
                    print(json.dumps({key:value for key,value in row.items() if key!='native'}),flush=True)
                finally:
                    if child is not None and child.poll() is None:
                        child.send_signal(signal.SIGINT)
                        try:
                            child.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            child.kill(); child.wait()
                    for helper in helpers:
                        helper.terminate()
                    for helper in helpers:
                        try:
                            helper.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            helper.kill(); helper.wait(timeout=5)
                    write(target/'post-processes.json',sample())
                    if tmp.exists() and list(tmp.iterdir()):
                        shutil.move(str(tmp),str(target/'retained-interrupted-scenarios'))
            if child.returncode:
                print('Unexpected failure retained; stop this phase for investigation',flush=True)
                return 1
    return 0


if __name__=='__main__':
    if len(sys.argv)>1 and sys.argv[1]=='--worker':
        load(sys.argv[2],float(sys.argv[3]),pathlib.Path(sys.argv[4]))
    else:
        sys.exit(main())

"""Runs a command in a job of Windows that may have 1.5 GB in all of its processes together, and says how much it had."""
import ctypes as c, subprocess, sys
class Info(c.Structure):
    _fields_ = [('t1', c.c_int64), ('t2', c.c_int64), ('flags', c.c_uint32), ('w1', c.c_size_t), ('w2', c.c_size_t), ('active', c.c_uint32), ('affinity', c.c_size_t), ('prio', c.c_uint32), ('sched', c.c_uint32),
                ('io', c.c_uint64 * 6), ('process', c.c_size_t), ('job', c.c_size_t), ('peak_process', c.c_size_t), ('peak_job', c.c_size_t)]
k = c.WinDLL('kernel32', use_last_error=True); k.CreateJobObjectW.restype = c.c_void_p; k.GetCurrentProcess.restype = c.c_void_p
job = c.c_void_p(k.CreateJobObjectW(None, None)); i = Info(); i.flags = 0x200; i.job = 1536 << 20
if not (k.SetInformationJobObject(job, 9, c.byref(i), c.sizeof(i)) and k.AssignProcessToJobObject(job, c.c_void_p(k.GetCurrentProcess()))): sys.exit('no memory limit, so nothing runs')
code = subprocess.run(sys.argv[1:]).returncode
k.QueryInformationJobObject(job, 9, c.byref(i), c.sizeof(i), None); print('peak of memory, all processes', i.peak_job >> 20, 'MB', flush=True); sys.exit(code)

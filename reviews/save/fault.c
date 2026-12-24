// LD_PRELOAD: counts every call that changes the disk, and at number FP_N kills the process or makes it (or all from it on) fail.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>
static int on=-1, n, at, err, from, half, stopit, lg=-1; static long shift; static char*only; static int at2, cnt, killat; static char*list;
#define REAL(f) ({ static __typeof__(&f) p; if(!p) p=(__typeof__(&f))dlsym(RTLD_NEXT,#f); p; })
static void init(void){ char c[32]=""; int e=errno; on=0; int f=REAL(open)("/proc/self/comm",O_RDONLY); if(f>=0){ if(REAL(read)(f,c,31)<0){} close(f);} 
 if(!strncmp(c,"tanda",5)){ on=1; char*s; at=(s=getenv("FP_N"))?atoi(s):0; err=(s=getenv("FP_ERR"))?atoi(s):0; from=getenv("FP_FROM")!=0; stopit=getenv("FP_STOP")!=0; shift=(s=getenv("FP_SHIFT"))?atol(s):0;
  only=getenv("FP_ONLY"); at2=(s=getenv("FP_N2"))?atoi(s):0; cnt=(s=getenv("FP_COUNT"))?atoi(s):0; killat=(s=getenv("FP_KILL"))?atoi(s):0; list=getenv("FP_LIST");
  if((s=getenv("FP_LOG"))) lg=REAL(open)(s,O_WRONLY|O_CREAT|O_APPEND|O_CLOEXEC,0644);} errno=e; }
static int hit(const char*w,const char*p,const char*q){ if(on<0) init(); if(!on||(only&&strncmp(w,only,strlen(only)))) return 0; int k=__sync_add_and_fetch(&n,1);
 if(lg>=0){ char b[900]; int l=snprintf(b,900,"%d %s %s %s\n",k,w,p?p:"",q?q:""); if(REAL(write)(lg,b,l)<0){} }
 if(killat&&k==killat){ if(half) return 2; kill(getpid(),SIGKILL); _exit(137); }
 if(list&&err){ char b[16]; snprintf(b,16,",%d,",k); if(strstr(list,b)){ errno=err; return 1; } }
 if(!at) return 0; if(k==at&&stopit){ kill(getpid(),SIGSTOP); return 0; } if(k==at&&!err){ if(half) return 2; kill(getpid(),SIGKILL); _exit(137); }
 if(err&&(k==at||k==at2||(from&&k>at&&(!cnt||k<at+cnt)))){ errno=err; return 1; } return 0; }
static const char* fdn(int fd,char*b){ char p[40]; snprintf(p,40,"/proc/self/fd/%d",fd); ssize_t l=readlink(p,b,399); b[l<0?0:l]=0; return b; }
#define OPENB(name) int name(const char*p,int fl,...){ mode_t m=0; if(fl&(O_CREAT|O_TMPFILE)){va_list a;va_start(a,fl);m=va_arg(a,int);va_end(a);} if((fl&O_CREAT)&&hit("create",p,0)) return -1; return REAL(name)(p,fl,m);} 
OPENB(open) OPENB(open64)
int openat(int d,const char*p,int fl,...){ mode_t m=0; if(fl&O_CREAT){va_list a;va_start(a,fl);m=va_arg(a,int);va_end(a);} if((fl&O_CREAT)&&hit("create",p,0)) return -1; return REAL(openat)(d,p,fl,m);} 
ssize_t write(int fd,const void*b,size_t l){ char x[400]; if(fd<=2) return REAL(write)(fd,b,l); half=1; int h=hit("write",fdn(fd,x),0); half=0; if(h==1) return -1; if(h==2){ if(REAL(write)(fd,b,l/2)<0){} kill(getpid(),SIGKILL); _exit(137); } return REAL(write)(fd,b,l);} 
#define TWO(f) int f(const char*a,const char*b){ return hit(#f,a,b)?-1:REAL(f)(a,b);} 
TWO(rename) TWO(link)
int linkat(int a,const char*p,int b,const char*q,int f){ return hit("linkat",p,q)?-1:REAL(linkat)(a,p,b,q,f);} 
#define ONE(f) int f(const char*a){ return hit(#f,a,0)?-1:REAL(f)(a);} 
ONE(unlink) ONE(rmdir)
int unlinkat(int d,const char*p,int f){ return hit("unlinkat",p,0)?-1:REAL(unlinkat)(d,p,f);} 
int mkdir(const char*p,mode_t m){ return hit("mkdir",p,0)?-1:REAL(mkdir)(p,m);} 
int chmod(const char*p,mode_t m){ return hit("chmod",p,0)?-1:REAL(chmod)(p,m);} 
int fchmod(int fd,mode_t m){ char x[400]; return hit("fchmod",fdn(fd,x),0)?-1:REAL(fchmod)(fd,m);} 
int fsync(int fd){ char x[400]; return hit("fsync",fdn(fd,x),0)?-1:REAL(fsync)(fd);} 
int fdatasync(int fd){ char x[400]; return hit("fdatasync",fdn(fd,x),0)?-1:REAL(fdatasync)(fd);} 
int futimens(int fd,const struct timespec t[2]){ char x[400]; return hit("futimens",fdn(fd,x),0)?-1:REAL(futimens)(fd,t);} 
ssize_t copy_file_range(int a,off64_t*x,int b,off64_t*y,size_t l,unsigned f){ char z[400]; if(hit("copy_file_range",fdn(b,z),0)) return -1; return REAL(copy_file_range)(a,x,b,y,l,f);} 
int clock_gettime(clockid_t c,struct timespec*t){ int r=REAL(clock_gettime)(c,t); if(on<0) init(); if(on==1&&c==CLOCK_REALTIME) t->tv_sec+=shift; return r;} 
// What a look at a file says. FP_TIME=fixed: all have one time; FP_TIME=2: whole even seconds only. FP_INO=zero: no numbers; FP_INO=moving: another number at each look.
static int tmode=-1, imode; static unsigned long long moving=1000;
static void looks(void){ if(on<0) init(); if(tmode<0){ char*s=getenv("FP_TIME"); int t=!on||!s?0:!strcmp(s,"fixed")?1:2; s=getenv("FP_INO"); imode=!on||!s?0:!strcmp(s,"zero")?1:2; tmode=t; } }
int statx(int d,const char*p,int f,unsigned m,struct statx*s){ int r=REAL(statx)(d,p,f,m,s); looks(); if(r==0&&S_ISREG(s->stx_mode)){
 if(tmode==1){ s->stx_mtime.tv_sec=1700000000; s->stx_mtime.tv_nsec=0; } if(tmode==2){ s->stx_mtime.tv_sec&=~1LL; s->stx_mtime.tv_nsec=0; s->stx_ctime.tv_sec&=~1LL; s->stx_ctime.tv_nsec=0; }
 if(imode==1) s->stx_ino=0; if(imode==2) s->stx_ino=__sync_add_and_fetch(&moving,1); } return r; }
static int alter(int r,struct stat*s){ int e=errno; looks(); if(r==0&&S_ISREG(s->st_mode)){ if(tmode==1){ s->st_mtim.tv_sec=1700000000; s->st_mtim.tv_nsec=0; } if(tmode==2){ s->st_mtim.tv_sec&=~1L; s->st_mtim.tv_nsec=0; s->st_ctim.tv_sec&=~1L; s->st_ctim.tv_nsec=0; }
 if(imode==1) s->st_ino=0; if(imode==2) s->st_ino=__sync_add_and_fetch(&moving,1); } errno=e; return r; }
int stat(const char*p,struct stat*s){ return alter(REAL(stat)(p,s),s);} 
int lstat(const char*p,struct stat*s){ return alter(REAL(lstat)(p,s),s);} 
int fstat(int f,struct stat*s){ return alter(REAL(fstat)(f,s),s);} 
int stat64(const char*p,struct stat64*s){ return alter(REAL(stat64)(p,s),(struct stat*)s);} 
int lstat64(const char*p,struct stat64*s){ return alter(REAL(lstat64)(p,s),(struct stat*)s);} 
int fstat64(int f,struct stat64*s){ return alter(REAL(fstat64)(f,s),(struct stat*)s);} 
// Only with FP_ONLY=close: the file is closed, and the call says that something went wrong, as network folders do.
int close(int fd){ char x[400]; int bad=0; if(on==1&&only&&!strcmp(only,"close")&&fd>2){ int fl=fcntl(fd,F_GETFL); if(fl>=0&&(fl&O_ACCMODE)!=O_RDONLY&&fd!=lg) bad=hit("close",fdn(fd,x),0); } int e=errno; int r=REAL(close)(fd); if(bad){ errno=e; return -1; } return r; }

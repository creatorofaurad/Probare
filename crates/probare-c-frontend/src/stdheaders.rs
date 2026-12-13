//! Built-in ISO C11/C17 standard library headers, POSIX headers, and Linux kernel macros.
//!
//! Eliminates any dependency on system clang/glibc headers during verification parsing
//! while remaining 100% deterministic across host environments.

/// Looks up a built-in standard C11/C17, POSIX, or kernel header by its `<header.h>` name.
pub fn lookup_builtin_header(name: &str) -> Option<&'static str> {
    match name {
        "stddef.h" => Some(STDDEF_H),
        "stdint.h" => Some(STDINT_H),
        "stdbool.h" => Some(STDBOOL_H),
        "stdarg.h" => Some(STDARG_H),
        "limits.h" => Some(LIMITS_H),
        "float.h" => Some(FLOAT_H),
        "stdio.h" => Some(STDIO_H),
        "stdlib.h" => Some(STDLIB_H),
        "string.h" => Some(STRING_H),
        "ctype.h" => Some(CTYPE_H),
        "math.h" => Some(MATH_H),
        "time.h" => Some(TIME_H),
        "signal.h" => Some(SIGNAL_H),
        "setjmp.h" => Some(SETJMP_H),
        "errno.h" => Some(ERRNO_H),
        "assert.h" => Some(ASSERT_H),
        "alloca.h" => Some(ALLOCA_H),
        "complex.h" => Some(COMPLEX_H),
        "fenv.h" => Some(FENV_H),
        "inttypes.h" => Some(INTTYPES_H),
        "iso646.h" => Some(ISO646_H),
        "tgmath.h" => Some(TGMATH_H),
        "wchar.h" => Some(WCHAR_H),
        "wctype.h" => Some(WCTYPE_H),
        // POSIX & Linux headers used across CASTLE-C250 and kernel harnesses
        "unistd.h" => Some(UNISTD_H),
        "fcntl.h" => Some(FCNTL_H),
        "pthread.h" => Some(PTHREAD_H),
        "sys/types.h" => Some(SYS_TYPES_H),
        "sys/socket.h" => Some(SYS_SOCKET_H),
        "sys/wait.h" => Some(SYS_WAIT_H),
        "arpa/inet.h" => Some(ARPA_INET_H),
        "netinet/in.h" => Some(NETINET_IN_H),
        "libgen.h" => Some(LIBGEN_H),
        "termios.h" => Some(TERMIOS_H),
        "linux/kernel.h" | "linux/compiler.h" => Some(LINUX_KERNEL_H),
        _ => None,
    }
}

/// All 24 ISO C11/C17 standard header names guaranteed to be available built-in.
pub const STANDARD_C11_HEADERS: &[&str] = &[
    "stdlib.h",
    "string.h",
    "stdio.h",
    "stdint.h",
    "stdbool.h",
    "stddef.h",
    "limits.h",
    "float.h",
    "math.h",
    "time.h",
    "signal.h",
    "setjmp.h",
    "errno.h",
    "assert.h",
    "alloca.h",
    "complex.h",
    "fenv.h",
    "inttypes.h",
    "iso646.h",
    "tgmath.h",
    "wchar.h",
    "wctype.h",
    "ctype.h",
    "stdarg.h",
];

const STDDEF_H: &str = r#"
#ifndef _PROBARE_STDDEF_H
#define _PROBARE_STDDEF_H
typedef unsigned long size_t;
typedef long ptrdiff_t;
typedef int wchar_t;
typedef long double max_align_t;
#ifndef NULL
#define NULL ((void*)0)
#endif
#define offsetof(type, member) __builtin_offsetof(type, member)
#endif
"#;

const STDINT_H: &str = r#"
#ifndef _PROBARE_STDINT_H
#define _PROBARE_STDINT_H
typedef signed char int8_t;
typedef short int16_t;
typedef int int32_t;
typedef long int64_t;
typedef unsigned char uint8_t;
typedef unsigned short uint16_t;
typedef unsigned int uint32_t;
typedef unsigned long uint64_t;
typedef signed char int_least8_t;
typedef short int_least16_t;
typedef int int_least32_t;
typedef long int_least64_t;
typedef unsigned char uint_least8_t;
typedef unsigned short uint_least16_t;
typedef unsigned int uint_least32_t;
typedef unsigned long uint_least64_t;
typedef signed char int_fast8_t;
typedef long int_fast16_t;
typedef long int_fast32_t;
typedef long int_fast64_t;
typedef unsigned char uint_fast8_t;
typedef unsigned long uint_fast16_t;
typedef unsigned long uint_fast32_t;
typedef unsigned long uint_fast64_t;
typedef long intptr_t;
typedef unsigned long uintptr_t;
typedef long intmax_t;
typedef unsigned long uintmax_t;
#define INT8_MIN (-128)
#define INT8_MAX 127
#define UINT8_MAX 255U
#define INT16_MIN (-32768)
#define INT16_MAX 32767
#define UINT16_MAX 65535U
#define INT32_MIN (-2147483647 - 1)
#define INT32_MAX 2147483647
#define UINT32_MAX 4294967295U
#define INT64_MIN (-9223372036854775807L - 1)
#define INT64_MAX 9223372036854775807L
#define UINT64_MAX 18446744073709551615UL
#define SIZE_MAX 18446744073709551615UL
#define PTRDIFF_MIN INT64_MIN
#define PTRDIFF_MAX INT64_MAX
#define INT8_C(c) c
#define INT16_C(c) c
#define INT32_C(c) c
#define INT64_C(c) c ## L
#define UINT8_C(c) c
#define UINT16_C(c) c
#define UINT32_C(c) c ## U
#define UINT64_C(c) c ## UL
#endif
"#;

const STDBOOL_H: &str = r#"
#ifndef _PROBARE_STDBOOL_H
#define _PROBARE_STDBOOL_H
#define bool _Bool
#define true 1
#define false 0
#define __bool_true_false_are_defined 1
#endif
"#;

const STDARG_H: &str = r#"
#ifndef _PROBARE_STDARG_H
#define _PROBARE_STDARG_H
typedef __builtin_va_list va_list;
#define va_start(ap, last) __builtin_va_start(ap, last)
#define va_end(ap) __builtin_va_end(ap)
#define va_copy(d, s) __builtin_va_copy(d, s)
#define va_arg(ap, type) (*(type*)0)
#endif
"#;

const LIMITS_H: &str = r#"
#ifndef _PROBARE_LIMITS_H
#define _PROBARE_LIMITS_H
#define CHAR_BIT 8
#define SCHAR_MIN (-128)
#define SCHAR_MAX 127
#define UCHAR_MAX 255
#define CHAR_MIN (-128)
#define CHAR_MAX 127
#define SHRT_MIN (-32768)
#define SHRT_MAX 32767
#define USHRT_MAX 65535
#define INT_MIN (-2147483647 - 1)
#define INT_MAX 2147483647
#define UINT_MAX 4294967295U
#define LONG_MIN (-9223372036854775807L - 1)
#define LONG_MAX 9223372036854775807L
#define ULONG_MAX 18446744073709551615UL
#define LLONG_MIN (-9223372036854775807LL - 1)
#define LLONG_MAX 9223372036854775807LL
#define ULLONG_MAX 18446744073709551615ULL
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
#ifndef NAME_MAX
#define NAME_MAX 255
#endif
#endif
"#;

const FLOAT_H: &str = r#"
#ifndef _PROBARE_FLOAT_H
#define _PROBARE_FLOAT_H
#define FLT_RADIX 2
#define FLT_MANT_DIG 24
#define DBL_MANT_DIG 53
#define LDBL_MANT_DIG 64
#define FLT_DIG 6
#define DBL_DIG 15
#define FLT_MIN 1.17549435e-38F
#define FLT_MAX 3.40282347e+38F
#define FLT_EPSILON 1.19209290e-07F
#define DBL_MIN 2.2250738585072014e-308
#define DBL_MAX 1.7976931348623157e+308
#define DBL_EPSILON 2.2204460492503131e-16
#endif
"#;

const STDIO_H: &str = r#"
#ifndef _PROBARE_STDIO_H
#define _PROBARE_STDIO_H
#include <stddef.h>
#include <stdarg.h>
typedef struct _IO_FILE FILE;
typedef long fpos_t;
typedef long ssize_t;
#define EOF (-1)
#ifndef BUFSIZ
#define BUFSIZ 8192
#endif
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#define FILENAME_MAX 4096
extern FILE *stdin;
extern FILE *stdout;
extern FILE *stderr;
int printf(const char *fmt, ...);
int fprintf(FILE *stream, const char *fmt, ...);
int sprintf(char *str, const char *fmt, ...);
int snprintf(char *str, size_t size, const char *fmt, ...);
int vprintf(const char *fmt, va_list ap);
int vfprintf(FILE *stream, const char *fmt, va_list ap);
int vsnprintf(char *str, size_t size, const char *fmt, va_list ap);
int scanf(const char *fmt, ...);
int fscanf(FILE *stream, const char *fmt, ...);
int sscanf(const char *str, const char *fmt, ...);
int puts(const char *s);
int fputs(const char *s, FILE *stream);
int putchar(int c);
int fputc(int c, FILE *stream);
int putc(int c, FILE *stream);
int getchar(void);
int fgetc(FILE *stream);
int getc(FILE *stream);
int ungetc(int c, FILE *stream);
char *fgets(char *s, int size, FILE *stream);
char *gets(char *s);
FILE *fopen(const char *path, const char *mode);
FILE *freopen(const char *path, const char *mode, FILE *stream);
FILE *fdopen(int fd, const char *mode);
FILE *popen(const char *command, const char *type);
int pclose(FILE *stream);
int fclose(FILE *stream);
int fflush(FILE *stream);
size_t fread(void *ptr, size_t size, size_t nmemb, FILE *stream);
size_t fwrite(const void *ptr, size_t size, size_t nmemb, FILE *stream);
int fseek(FILE *stream, long offset, int whence);
long ftell(FILE *stream);
void rewind(FILE *stream);
int feof(FILE *stream);
int ferror(FILE *stream);
void clearerr(FILE *stream);
void perror(const char *s);
int remove(const char *pathname);
int rename(const char *oldpath, const char *newpath);
int fileno(FILE *stream);
ssize_t getline(char **lineptr, size_t *n, FILE *stream);
#endif
"#;

const STDLIB_H: &str = r#"
#ifndef _PROBARE_STDLIB_H
#define _PROBARE_STDLIB_H
#include <stddef.h>
#define EXIT_SUCCESS 0
#define EXIT_FAILURE 1
#define RAND_MAX 2147483647
typedef struct { int quot; int rem; } div_t;
typedef struct { long quot; long rem; } ldiv_t;
typedef struct { long long quot; long long rem; } lldiv_t;
void *malloc(size_t size);
void *calloc(size_t nmemb, size_t size);
void *realloc(void *ptr, size_t size);
void *aligned_alloc(size_t alignment, size_t size);
void free(void *ptr);
_Noreturn void exit(int status);
_Noreturn void _Exit(int status);
_Noreturn void abort(void);
int atexit(void (*func)(void));
int system(const char *command);
char *getenv(const char *name);
int setenv(const char *name, const char *value, int overwrite);
int unsetenv(const char *name);
int atoi(const char *nptr);
long atol(const char *nptr);
long long atoll(const char *nptr);
double atof(const char *nptr);
long strtol(const char *nptr, char **endptr, int base);
unsigned long strtoul(const char *nptr, char **endptr, int base);
long long strtoll(const char *nptr, char **endptr, int base);
unsigned long long strtoull(const char *nptr, char **endptr, int base);
double strtod(const char *nptr, char **endptr);
float strtof(const char *nptr, char **endptr);
int rand(void);
void srand(unsigned int seed);
int abs(int j);
long labs(long j);
long long llabs(long long j);
div_t div(int numer, int denom);
ldiv_t ldiv(long numer, long denom);
void qsort(void *base, size_t nmemb, size_t size, int (*compar)(const void *, const void *));
void *bsearch(const void *key, const void *base, size_t nmemb, size_t size, int (*compar)(const void *, const void *));
char *realpath(const char *path, char *resolved_path);
int mkstemp(char *template_str);
#endif
"#;

const STRING_H: &str = r#"
#ifndef _PROBARE_STRING_H
#define _PROBARE_STRING_H
#include <stddef.h>
void *memcpy(void *dest, const void *src, size_t n);
void *memmove(void *dest, const void *src, size_t n);
void *memset(void *s, int c, size_t n);
int memcmp(const void *s1, const void *s2, size_t n);
void *memchr(const void *s, int c, size_t n);
size_t strlen(const char *s);
size_t strnlen(const char *s, size_t maxlen);
char *strcpy(char *dest, const char *src);
char *strncpy(char *dest, const char *src, size_t n);
char *strcat(char *dest, const char *src);
char *strncat(char *dest, const char *src, size_t n);
int strcmp(const char *s1, const char *s2);
int strncmp(const char *s1, const char *s2, size_t n);
int strcasecmp(const char *s1, const char *s2);
int strncasecmp(const char *s1, const char *s2, size_t n);
char *strchr(const char *s, int c);
char *strrchr(const char *s, int c);
char *strstr(const char *haystack, const char *needle);
char *strpbrk(const char *s, const char *accept);
size_t strspn(const char *s, const char *accept);
size_t strcspn(const char *s, const char *reject);
char *strtok(char *str, const char *delim);
char *strtok_r(char *str, const char *delim, char **saveptr);
char *strdup(const char *s);
char *strndup(const char *s, size_t n);
char *strerror(int errnum);
void bzero(void *s, size_t n);
#endif
"#;

const CTYPE_H: &str = r#"
#ifndef _PROBARE_CTYPE_H
#define _PROBARE_CTYPE_H
int isalnum(int c);
int isalpha(int c);
int isblank(int c);
int iscntrl(int c);
int isdigit(int c);
int isgraph(int c);
int islower(int c);
int isprint(int c);
int ispunct(int c);
int isspace(int c);
int isupper(int c);
int isxdigit(int c);
int tolower(int c);
int toupper(int c);
#endif
"#;

const MATH_H: &str = r#"
#ifndef _PROBARE_MATH_H
#define _PROBARE_MATH_H
#define HUGE_VAL (__builtin_huge_val())
#define INFINITY (__builtin_inf())
#define NAN (__builtin_nan(""))
#define M_PI 3.14159265358979323846
#define M_E 2.7182818284590452354
double fabs(double x);
float fabsf(float x);
double sqrt(double x);
float sqrtf(float x);
double pow(double x, double y);
double sin(double x);
double cos(double x);
double tan(double x);
double exp(double x);
double log(double x);
double log2(double x);
double log10(double x);
double ceil(double x);
double floor(double x);
double round(double x);
double fmod(double x, double y);
int isnan(double x);
int isinf(double x);
int isfinite(double x);
#endif
"#;

const TIME_H: &str = r#"
#ifndef _PROBARE_TIME_H
#define _PROBARE_TIME_H
#include <stddef.h>
typedef long time_t;
typedef long clock_t;
#define CLOCKS_PER_SEC 1000000L
struct tm {
    int tm_sec;
    int tm_min;
    int tm_hour;
    int tm_mday;
    int tm_mon;
    int tm_year;
    int tm_wday;
    int tm_yday;
    int tm_isdst;
};
struct timespec {
    time_t tv_sec;
    long tv_nsec;
};
time_t time(time_t *tloc);
clock_t clock(void);
double difftime(time_t time1, time_t time0);
time_t mktime(struct tm *tm);
struct tm *localtime(const time_t *timep);
struct tm *gmtime(const time_t *timep);
char *ctime(const time_t *timep);
size_t strftime(char *s, size_t max, const char *format, const struct tm *tm);
int nanosleep(const struct timespec *req, struct timespec *rem);
#endif
"#;

const SIGNAL_H: &str = r#"
#ifndef _PROBARE_SIGNAL_H
#define _PROBARE_SIGNAL_H
typedef int sig_atomic_t;
typedef void (*sighandler_t)(int);
#define SIG_DFL ((sighandler_t)0)
#define SIG_IGN ((sighandler_t)1)
#define SIG_ERR ((sighandler_t)-1)
#define SIGHUP 1
#define SIGINT 2
#define SIGQUIT 3
#define SIGILL 4
#define SIGABRT 6
#define SIGFPE 8
#define SIGKILL 9
#define SIGSEGV 11
#define SIGPIPE 13
#define SIGALRM 14
#define SIGTERM 15
#define SIGCHLD 17
sighandler_t signal(int signum, sighandler_t handler);
int raise(int sig);
int kill(int pid, int sig);
#endif
"#;

const SETJMP_H: &str = r#"
#ifndef _PROBARE_SETJMP_H
#define _PROBARE_SETJMP_H
typedef long jmp_buf[8];
int setjmp(jmp_buf env);
_Noreturn void longjmp(jmp_buf env, int val);
#endif
"#;

const ERRNO_H: &str = r#"
#ifndef _PROBARE_ERRNO_H
#define _PROBARE_ERRNO_H
extern int *__errno_location(void);
#define errno (*__errno_location())
#define EPERM 1
#define ENOENT 2
#define ESRCH 3
#define EINTR 4
#define EIO 5
#define EBADF 9
#define EAGAIN 11
#define ENOMEM 12
#define EACCES 13
#define EFAULT 14
#define EBUSY 16
#define EEXIST 17
#define EINVAL 22
#define ENOSPC 28
#define ERANGE 34
#define EOVERFLOW 75
#endif
"#;

const ASSERT_H: &str = r#"
#ifndef _PROBARE_ASSERT_H
#define _PROBARE_ASSERT_H
_Noreturn void __assert_fail(const char *assertion, const char *file, unsigned int line, const char *function);
#ifdef NDEBUG
#define assert(expr) ((void)0)
#else
#define assert(expr) ((void)((expr) ? 0 : (__assert_fail(#expr, __FILE__, __LINE__, __func__), 0)))
#endif
#define static_assert _Static_assert
#endif
"#;

const ALLOCA_H: &str = r#"
#ifndef _PROBARE_ALLOCA_H
#define _PROBARE_ALLOCA_H
#include <stddef.h>
void *alloca(size_t size);
#endif
"#;

const COMPLEX_H: &str = r#"
#ifndef _PROBARE_COMPLEX_H
#define _PROBARE_COMPLEX_H
#define complex _Complex
#define imaginary _Imaginary
#define _Complex_I 1.0fi
#define I _Complex_I
double creal(double _Complex z);
double cimag(double _Complex z);
double cabs(double _Complex z);
#endif
"#;

const FENV_H: &str = r#"
#ifndef _PROBARE_FENV_H
#define _PROBARE_FENV_H
typedef unsigned int fexcept_t;
typedef struct { unsigned int __cw; } fenv_t;
#define FE_TONEAREST 0
#define FE_DOWNWARD 0x400
#define FE_UPWARD 0x800
#define FE_TOWARDZERO 0xc00
int fegetround(void);
int fesetround(int round);
int feclearexcept(int excepts);
int fetestexcept(int excepts);
#endif
"#;

const INTTYPES_H: &str = r#"
#ifndef _PROBARE_INTTYPES_H
#define _PROBARE_INTTYPES_H
#include <stdint.h>
#define PRId8 "d"
#define PRId16 "d"
#define PRId32 "d"
#define PRId64 "ld"
#define PRIu8 "u"
#define PRIu16 "u"
#define PRIu32 "u"
#define PRIu64 "lu"
#define PRIx32 "x"
#define PRIx64 "lx"
#define PRIX64 "lX"
#define SCNd32 "d"
#define SCNd64 "ld"
#define SCNu64 "lu"
intmax_t imaxabs(intmax_t j);
intmax_t strtoimax(const char *nptr, char **endptr, int base);
uintmax_t strtoumax(const char *nptr, char **endptr, int base);
#endif
"#;

const ISO646_H: &str = r#"
#ifndef _PROBARE_ISO646_H
#define _PROBARE_ISO646_H
#define and &&
#define and_eq &=
#define bitand &
#define bitor |
#define compl ~
#define not !
#define not_eq !=
#define or ||
#define or_eq |=
#define xor ^
#define xor_eq ^=
#endif
"#;

const TGMATH_H: &str = r#"
#ifndef _PROBARE_TGMATH_H
#define _PROBARE_TGMATH_H
#include <math.h>
#include <complex.h>
#endif
"#;

const WCHAR_H: &str = r#"
#ifndef _PROBARE_WCHAR_H
#define _PROBARE_WCHAR_H
#include <stddef.h>
#include <stdarg.h>
typedef unsigned int wint_t;
typedef struct { int __count; unsigned int __value; } mbstate_t;
#define WEOF ((wint_t)0xffffffffU)
size_t wcslen(const wchar_t *s);
wchar_t *wcscpy(wchar_t *dest, const wchar_t *src);
int wcscmp(const wchar_t *s1, const wchar_t *s2);
#endif
"#;

const WCTYPE_H: &str = r#"
#ifndef _PROBARE_WCTYPE_H
#define _PROBARE_WCTYPE_H
#include <wchar.h>
typedef unsigned long wctype_t;
typedef const int *wctrans_t;
int iswalnum(wint_t wc);
int iswalpha(wint_t wc);
int iswdigit(wint_t wc);
int iswspace(wint_t wc);
wint_t towlower(wint_t wc);
wint_t towupper(wint_t wc);
#endif
"#;

const SYS_TYPES_H: &str = r#"
#ifndef _PROBARE_SYS_TYPES_H
#define _PROBARE_SYS_TYPES_H
#include <stddef.h>
#include <stdint.h>
typedef long ssize_t;
typedef long off_t;
typedef int pid_t;
typedef unsigned int uid_t;
typedef unsigned int gid_t;
typedef unsigned int mode_t;
typedef unsigned int socklen_t;
typedef unsigned short sa_family_t;
typedef unsigned short in_port_t;
typedef unsigned int in_addr_t;
#endif
"#;

const UNISTD_H: &str = r#"
#ifndef _PROBARE_UNISTD_H
#define _PROBARE_UNISTD_H
#include <sys/types.h>
#define STDIN_FILENO 0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2
#define F_OK 0
#define R_OK 4
#define W_OK 2
#define X_OK 1
ssize_t read(int fd, void *buf, size_t count);
ssize_t write(int fd, const void *buf, size_t count);
int close(int fd);
off_t lseek(int fd, off_t offset, int whence);
int access(const char *pathname, int mode);
int unlink(const char *pathname);
int chdir(const char *path);
char *getcwd(char *buf, size_t size);
unsigned int sleep(unsigned int seconds);
int usleep(unsigned int usec);
pid_t fork(void);
pid_t getpid(void);
pid_t getppid(void);
uid_t getuid(void);
uid_t geteuid(void);
int setuid(uid_t uid);
int pipe(int pipefd[2]);
int dup(int oldfd);
int dup2(int oldfd, int newfd);
int execv(const char *path, char *const argv[]);
int execvp(const char *file, char *const argv[]);
int execl(const char *path, const char *arg, ...);
int execlp(const char *file, const char *arg, ...);
int isatty(int fd);
int getopt(int argc, char *const argv[], const char *optstring);
extern char *optarg;
extern int optind;
#endif
"#;

const FCNTL_H: &str = r#"
#ifndef _PROBARE_FCNTL_H
#define _PROBARE_FCNTL_H
#include <sys/types.h>
#define O_RDONLY 0
#define O_WRONLY 1
#define O_RDWR 2
#define O_CREAT 0100
#define O_EXCL 0200
#define O_TRUNC 01000
#define O_APPEND 02000
#define O_NONBLOCK 04000
#define O_NOFOLLOW 0400000
#define S_IRUSR 0400
#define S_IWUSR 0200
#define S_IXUSR 0100
#define S_IRWXU 0700
#define S_IRGRP 0040
#define S_IROTH 0004
int open(const char *pathname, int flags, ...);
int creat(const char *pathname, mode_t mode);
int fcntl(int fd, int cmd, ...);
#endif
"#;

const PTHREAD_H: &str = r#"
#ifndef _PROBARE_PTHREAD_H
#define _PROBARE_PTHREAD_H
#include <stddef.h>
typedef unsigned long pthread_t;
typedef struct { int __opaque[10]; } pthread_mutex_t;
typedef struct { int __opaque[12]; } pthread_cond_t;
typedef struct { int __opaque[14]; } pthread_attr_t;
typedef struct { int __opaque[2]; } pthread_mutexattr_t;
typedef struct { int __opaque[2]; } pthread_condattr_t;
#define PTHREAD_MUTEX_INITIALIZER {{0}}
#define PTHREAD_COND_INITIALIZER {{0}}
int pthread_create(pthread_t *thread, const pthread_attr_t *attr, void *(*start_routine)(void *), void *arg);
int pthread_join(pthread_t thread, void **retval);
int pthread_detach(pthread_t thread);
_Noreturn void pthread_exit(void *retval);
pthread_t pthread_self(void);
int pthread_mutex_init(pthread_mutex_t *mutex, const pthread_mutexattr_t *attr);
int pthread_mutex_destroy(pthread_mutex_t *mutex);
int pthread_mutex_lock(pthread_mutex_t *mutex);
int pthread_mutex_trylock(pthread_mutex_t *mutex);
int pthread_mutex_unlock(pthread_mutex_t *mutex);
int pthread_cond_init(pthread_cond_t *cond, const pthread_condattr_t *attr);
int pthread_cond_destroy(pthread_cond_t *cond);
int pthread_cond_wait(pthread_cond_t *cond, pthread_mutex_t *mutex);
int pthread_cond_signal(pthread_cond_t *cond);
int pthread_cond_broadcast(pthread_cond_t *cond);
#endif
"#;

const SYS_SOCKET_H: &str = r#"
#ifndef _PROBARE_SYS_SOCKET_H
#define _PROBARE_SYS_SOCKET_H
#include <sys/types.h>
#define AF_INET 2
#define AF_INET6 10
#define PF_INET AF_INET
#define SOCK_STREAM 1
#define SOCK_DGRAM 2
#define SOL_SOCKET 1
#define SO_REUSEADDR 2
#define SHUT_RD 0
#define SHUT_WR 1
#define SHUT_RDWR 2
struct sockaddr {
    sa_family_t sa_family;
    char sa_data[14];
};
int socket(int domain, int type, int protocol);
int bind(int sockfd, const struct sockaddr *addr, socklen_t addrlen);
int listen(int sockfd, int backlog);
int accept(int sockfd, struct sockaddr *addr, socklen_t *addrlen);
int connect(int sockfd, const struct sockaddr *addr, socklen_t addrlen);
ssize_t send(int sockfd, const void *buf, size_t len, int flags);
ssize_t recv(int sockfd, void *buf, size_t len, int flags);
int setsockopt(int sockfd, int level, int optname, const void *optval, socklen_t optlen);
int shutdown(int sockfd, int how);
#endif
"#;

const SYS_WAIT_H: &str = r#"
#ifndef _PROBARE_SYS_WAIT_H
#define _PROBARE_SYS_WAIT_H
#include <sys/types.h>
#define WNOHANG 1
#define WIFEXITED(s) (((s) & 0x7f) == 0)
#define WEXITSTATUS(s) (((s) & 0xff00) >> 8)
pid_t wait(int *wstatus);
pid_t waitpid(pid_t pid, int *wstatus, int options);
#endif
"#;

const NETINET_IN_H: &str = r#"
#ifndef _PROBARE_NETINET_IN_H
#define _PROBARE_NETINET_IN_H
#include <sys/socket.h>
#define INADDR_ANY ((in_addr_t)0x00000000)
#define INADDR_LOOPBACK ((in_addr_t)0x7f000001)
#define IPPROTO_TCP 6
#define IPPROTO_UDP 17
struct in_addr {
    in_addr_t s_addr;
};
struct sockaddr_in {
    sa_family_t sin_family;
    in_port_t sin_port;
    struct in_addr sin_addr;
    unsigned char sin_zero[8];
};
uint16_t htons(uint16_t hostshort);
uint16_t ntohs(uint16_t netshort);
uint32_t htonl(uint32_t hostlong);
uint32_t ntohl(uint32_t netlong);
#endif
"#;

const ARPA_INET_H: &str = r#"
#ifndef _PROBARE_ARPA_INET_H
#define _PROBARE_ARPA_INET_H
#include <netinet/in.h>
in_addr_t inet_addr(const char *cp);
int inet_pton(int af, const char *src, void *dst);
const char *inet_ntop(int af, const void *src, char *dst, socklen_t size);
char *inet_ntoa(struct in_addr in);
#endif
"#;

const LIBGEN_H: &str = r#"
#ifndef _PROBARE_LIBGEN_H
#define _PROBARE_LIBGEN_H
char *dirname(char *path);
char *basename(char *path);
#endif
"#;

const TERMIOS_H: &str = r#"
#ifndef _PROBARE_TERMIOS_H
#define _PROBARE_TERMIOS_H
typedef unsigned int tcflag_t;
typedef unsigned char cc_t;
typedef unsigned int speed_t;
#define NCCS 32
#define ECHO 0000010
#define ICANON 0000002
#define TCSANOW 0
#define TCSADRAIN 1
#define TCSAFLUSH 2
struct termios {
    tcflag_t c_iflag;
    tcflag_t c_oflag;
    tcflag_t c_cflag;
    tcflag_t c_lflag;
    cc_t c_line;
    cc_t c_cc[NCCS];
    speed_t c_ispeed;
    speed_t c_ospeed;
};
int tcgetattr(int fd, struct termios *termios_p);
int tcsetattr(int fd, int optional_actions, const struct termios *termios_p);
#endif
"#;

const LINUX_KERNEL_H: &str = r#"
#ifndef _PROBARE_LINUX_KERNEL_H
#define _PROBARE_LINUX_KERNEL_H
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#define __must_be_array(a) (0)
#define ARRAY_SIZE(arr) (sizeof(arr) / sizeof((arr)[0]) + __must_be_array(arr))
#define sizeof_field(TYPE, MEMBER) sizeof((((TYPE *)0)->MEMBER))
#define container_of(ptr, type, member) ({ \
    const typeof(((type *)0)->member) *__mptr = (ptr); \
    (type *)((char *)__mptr - offsetof(type, member)); \
})
#define likely(x) __builtin_expect(!!(x), 1)
#define unlikely(x) __builtin_expect(!!(x), 0)
#define barrier() __asm__ __volatile__("" : : : "memory")
#define READ_ONCE(x) (*(const volatile typeof(x) *)&(x))
#define WRITE_ONCE(x, val) do { *(volatile typeof(x) *)&(x) = (val); } while (0)
#endif
"#;

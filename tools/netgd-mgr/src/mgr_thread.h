/* Threads, mutexes, condition variables: KOS kthreads on the Dreamcast (DreamSDK's KOS 2.3 ships pthread.h but no
   pthread library), POSIX threads in the host build. */
#ifndef MGR_THREAD_H
#define MGR_THREAD_H
#include <stddef.h>

#ifdef MGR_HOST
#include <pthread.h>
typedef pthread_mutex_t mgr_mutex_t;
typedef pthread_cond_t mgr_cond_t;
static inline void mx_init(mgr_mutex_t *m) { pthread_mutex_init(m, NULL); }
static inline void mx_lock(mgr_mutex_t *m) { pthread_mutex_lock(m); }
static inline void mx_unlock(mgr_mutex_t *m) { pthread_mutex_unlock(m); }
static inline int mx_trylock(mgr_mutex_t *m) { return pthread_mutex_trylock(m) == 0; }
static inline void cv_init(mgr_cond_t *c) { pthread_cond_init(c, NULL); }
static inline void cv_wait(mgr_cond_t *c, mgr_mutex_t *m) { pthread_cond_wait(c, m); }
static inline void cv_signal(mgr_cond_t *c) { pthread_cond_signal(c); }
static inline int mgr_thread(void *(*fn)(void *), void *arg, size_t stack)
{
    pthread_t t;
    pthread_attr_t at;
    int r;
    pthread_attr_init(&at);
    pthread_attr_setstacksize(&at, stack);
    pthread_attr_setdetachstate(&at, PTHREAD_CREATE_DETACHED);
    r = pthread_create(&t, &at, fn, arg);
    pthread_attr_destroy(&at);
    return r == 0 ? 0 : -1;
}
#else
#include <kos/thread.h>
#include <kos/mutex.h>
#include <kos/cond.h>
typedef mutex_t mgr_mutex_t;
typedef condvar_t mgr_cond_t;
static inline void mx_init(mgr_mutex_t *m) { mutex_init(m, MUTEX_TYPE_NORMAL); }
static inline void mx_lock(mgr_mutex_t *m) { mutex_lock(m); }
static inline void mx_unlock(mgr_mutex_t *m) { mutex_unlock(m); }
static inline int mx_trylock(mgr_mutex_t *m) { return mutex_trylock(m) == 0; }
static inline void cv_init(mgr_cond_t *c) { cond_init(c); }
static inline void cv_wait(mgr_cond_t *c, mgr_mutex_t *m) { cond_wait(c, m); }
static inline void cv_signal(mgr_cond_t *c) { cond_signal(c); }
static inline int mgr_thread(void *(*fn)(void *), void *arg, size_t stack)
{
    kthread_attr_t at = { 0 };
    at.create_detached = 1;
    at.stack_size = stack;
    at.prio = PRIO_DEFAULT;
    at.label = "netgd-mgr";
    return thd_create_ex(&at, fn, arg) ? 0 : -1;
}
#endif

#endif

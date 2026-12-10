// AICHA-ATELIER-SLM-01, the browser probe: what a one-thread build without C++ exceptions needs in place of the
// runtime's own. A C++ throw ends the program; a lock has nobody to keep out; no thread is ever created.
#include <pthread.h>
#include <stdlib.h>
#include <stddef.h>
void *__cxa_allocate_exception(size_t n) { (void)n; abort(); }
void __cxa_throw(void *a, void *b, void (*c)(void *)) { (void)a; (void)b; (void)c; abort(); }
int pthread_mutex_init(pthread_mutex_t *restrict m, const pthread_mutexattr_t *restrict a) { (void)m; (void)a; return 0; }
int pthread_mutex_lock(pthread_mutex_t *m) { (void)m; return 0; }
int pthread_mutex_unlock(pthread_mutex_t *m) { (void)m; return 0; }
int pthread_mutex_destroy(pthread_mutex_t *m) { (void)m; return 0; }
int pthread_cond_init(pthread_cond_t *restrict c, const pthread_condattr_t *restrict a) { (void)c; (void)a; return 0; }
int pthread_cond_broadcast(pthread_cond_t *c) { (void)c; return 0; }
int pthread_cond_signal(pthread_cond_t *c) { (void)c; return 0; }
int pthread_cond_wait(pthread_cond_t *restrict c, pthread_mutex_t *restrict m) { (void)c; (void)m; return 0; }
int pthread_cond_destroy(pthread_cond_t *c) { (void)c; return 0; }
int pthread_create(pthread_t *restrict t, const pthread_attr_t *restrict a, void *(*f)(void *), void *restrict arg) { (void)t; (void)a; (void)f; (void)arg; return 11; }
int pthread_join(pthread_t t, void **r) { (void)t; (void)r; return 0; }
// the engine's hook that offers a matrix product to the graphics processor: a page's first build has none
int stz_neural_gpu_try_mul_mat(int ith, void *op) { (void)ith; (void)op; return 0; }

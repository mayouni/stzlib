/* Whether quirc kept as many finder patterns as it has room for: what it met after them it never looked at, and its public
 * calls do not say so. vendor/quirc stays as its authors wrote it; this one question is asked of its own structure. */
#include "quirc_internal.h"

int stz_quirc_full(const struct quirc *q)
{
	return q->num_capstones >= QUIRC_MAX_CAPSTONES;
}

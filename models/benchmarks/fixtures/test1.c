#include "hddm_v.h"
#include <math.h>
#include <stdint.h>

#define HDDM_CLASS v
#include "worker.h"

static FixtureRecord *make_record(int index)
{
    v_HDDM_t *record = make_v_HDDM();
    v_GenericTag_t *tag = record->genericTag = make_v_GenericTag();
    tag->floatTag = make_v_FloatTag();
    tag->doubleTag = make_v_DoubleTag();
    tag->particleTag = make_v_ParticleTag();
    tag->stringTag = make_v_StringTag();
    tag->intTag = make_v_IntTag();
    tag->longTag = make_v_LongTag();
    tag->booleanTag = make_v_BooleanTag();
    tag->anyURITag = make_v_AnyURITag();

    tag->floatTag->pi = index ? -0.0f : 3.141593f;
    tag->doubleTag->pi = index ? INFINITY : 3.141592592636;
    tag->particleTag->pi = index ? Proton : PiPlus;
    tag->stringTag->quote = strdup(index ? "π+" : "");
    tag->intTag->magic = index ? INT32_MIN : INT32_MAX;
    tag->longTag->magic = index ? INT64_MIN : INT64_MAX;
    tag->booleanTag->truth = index;
    tag->anyURITag->uri = strdup(index ? "urn:gluex:test" : "https://www.gluex.org/");
    return record;
}

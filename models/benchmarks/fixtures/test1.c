#include "hddm_v.h"
#include <math.h>
#include <stdint.h>

#define HDDM_CLASS v
#define HDDM_FIXTURE_RECORDS 4
#define HDDM_FIXTURE_SETUP configure_limits
static void configure_limits(void);
#include "worker.h"

static int large_strings;

static void configure_limits(void)
{
    large_strings = getenv("HDDM_FIXTURE_LARGE") != NULL;
    if (large_strings) {
        set_v_HDDM_buffersize(2000000);
        set_v_HDDM_stringsize(2000000);
    }
}

static FixtureRecord *make_record(int index)
{
    static const char *quotes[] = {"", "a", "\377b", "π+"};
    static const char *uris[] = {"", "urn:x", "urn:xy"};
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

    const float floats[] = {3.141593f, -0.0f, -INFINITY, 0.0f};
    const double doubles[] = {3.141592592636, INFINITY, -0.0, 0.0};
    tag->floatTag->pi = floats[index];
    tag->doubleTag->pi = doubles[index];
    if (index == 3) {
        const uint32_t float_nan = UINT32_C(0x7fc12345);
        const uint64_t double_nan = UINT64_C(0x7ff8123456789abc);
        memcpy(&tag->floatTag->pi, &float_nan, sizeof(float_nan));
        memcpy(&tag->doubleTag->pi, &double_nan, sizeof(double_nan));
    }
    tag->particleTag->pi = index == 2 ? (Particle_t)199 : (index ? Proton : PiPlus);
    tag->stringTag->quote = strdup(quotes[index]);
    tag->intTag->magic = index % 2 ? INT32_MIN : INT32_MAX;
    tag->longTag->magic = index % 2 ? INT64_MIN : INT64_MAX;
    tag->booleanTag->truth = index % 2;
    if (index == 3) {
        size_t length = large_strings ? 1000003 : 999800;
        char *uri = malloc(length + 1);
        if (!uri)
            exit(EXIT_FAILURE);
        memcpy(uri, "urn:gluex:", 10);
        memset(uri + 10, 'a', length - 10);
        uri[length] = '\0';
        tag->anyURITag->uri = uri;
    }
    else {
        tag->anyURITag->uri = strdup(uris[index]);
    }
    return record;
}

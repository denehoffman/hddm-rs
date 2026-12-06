#include "hddm_b.h"

#define HDDM_CLASS b
#include "worker.h"

static FixtureRecord *make_record(int index)
{
    b_HDDM_t *record = make_b_HDDM();
    if (index == 1)
        return record;
    b_Event_t *event = record->event = make_b_Event();
    event->number = index;
    b_Measurements_t *measurements = event->measurements = make_b_Measurements(2);
    measurements->mult = 2;
    measurements->in[0].value = 11;
    measurements->in[1].value = 23;
    return record;
}

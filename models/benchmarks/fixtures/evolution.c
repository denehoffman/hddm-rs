#include "hddm_e.h"

#define HDDM_CLASS e
#include "worker.h"

static FixtureRecord *make_record(int index)
{
    e_HDDM_t *record = make_e_HDDM();
    e_Event_t *event = record->event = make_e_Event();
    event->number = index + 10;
    event->measurements = make_e_Measurements(1);
    if (index == 0) {
        event->measurements->mult = 1;
        event->measurements->in[0].value = 12.5;
    }
#ifdef SAW_e_Note_t
    event->note = make_e_Note();
    event->note->text = strdup("present in the extended schema");
#endif
    return record;
}

#include "hddm_e.h"
#include <stdint.h>

#define HDDM_CLASS e
#include "worker.h"

static FixtureRecord *make_record(int index)
{
    e_HDDM_t *record = make_e_HDDM();
    e_Event_t *event = record->event = make_e_Event();
    event->number = index + 10;
    event->z = INT64_C(0x123456789) - index;
    event->marker = make_e_Marker();
    event->marker->value = index + 30;
    event->measurements = make_e_Measurements(1);
    if (index == 0) {
        event->measurements->mult = 1;
        event->measurements->in[0].value = 12.5;
    }
    event->layout = make_e_Layout();
    event->limits = make_e_Limits(1);
    event->limits->mult = 1;
    event->limits->in[0].value = index + 40;
    event->units = make_e_Units();
    event->units->value = index + 50;
#ifdef SAW_e_Note_t
    event->note = make_e_Note();
    event->note->text = strdup("present in the extended schema");
    event->layout->updated = index + 60;
    event->modes = make_e_Modes(1);
    event->modes->mult = 1;
    event->modes->in[0].value = index + 70;
#else
    event->layout->old = index + 80;
    event->mode = make_e_Mode();
    event->mode->value = index + 90;
#endif
    return record;
}

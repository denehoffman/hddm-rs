#include "hddm_s.h"

#define HDDM_CLASS s
#include "worker.h"

static FixtureRecord *make_record(int index)
{
    s_HDDM_t *record = make_s_HDDM();
    if (index == 0) {
        s_Geometry_t *geometry = record->geometry = make_s_Geometry();
        geometry->md5reconstruction = strdup("reconstruction");
        geometry->md5simulation = strdup("simulation");
        geometry->md5smear = strdup("smear");
        return record;
    }

    s_PhysicsEvents_t *events = record->physicsEvents = make_s_PhysicsEvents(1);
    events->mult = 1;
    s_PhysicsEvent_t *event = &events->in[0];
    event->eventNo = 42;
    event->runNo = 90001;
    s_DataVersionStrings_t *versions = event->dataVersionStrings = make_s_DataVersionStrings(2);
    versions->mult = 2;
    versions->in[0].text = strdup("simulation-v1");
    versions->in[1].text = strdup("reconstruction-v2");
    s_CcdbContexts_t *contexts = event->ccdbContexts = make_s_CcdbContexts(1);
    contexts->mult = 1;
    contexts->in[0].text = strdup("variation=default");

    s_Reactions_t *reactions = event->reactions = make_s_Reactions(1);
    reactions->mult = 1;
    reactions->in[0].weight = 1.0f;
    s_Beam_t *beam = reactions->in[0].beam = make_s_Beam();
    beam->type = Gamma;
    beam->momentum = make_s_Momentum();
    beam->momentum->E = beam->momentum->pz = 8.5f;
    beam->momentum->momentum_double = make_s_Momentum_double();
    beam->momentum->momentum_double->E = beam->momentum->momentum_double->pz = 8.500000001;
    beam->properties = make_s_Properties();
    return record;
}

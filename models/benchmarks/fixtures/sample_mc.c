#include "hddm_mc.h"

#define HDDM_CLASS mc
#include "worker.h"

static FixtureRecord *make_record(int index)
{
    mc_HDDM_t *record = make_mc_HDDM();
    mc_PhysicsEvents_t *events = record->physicsEvents = make_mc_PhysicsEvents(2);
    events->mult = 2;
    for (int event = 0; event < 2; ++event) {
        events->in[event].eventNo = index * 2 + event + 1;
        events->in[event].runNo = 90001;
    }

    mc_Reactions_t *reactions = events->in[0].reactions = make_mc_Reactions(1);
    reactions->mult = 1;
    mc_Reaction_t *reaction = &reactions->in[0];
    reaction->type = 2;
    reaction->weight = index ? 0.5f : 1.0f;

    mc_Beam_t *beam = reaction->beam = make_mc_Beam();
    beam->type = Gamma;
    beam->momentum = make_mc_Momentum();
    beam->momentum->E = beam->momentum->pz = 9.0f;
    beam->momentum->momentum_double = make_mc_Momentum_double();
    beam->momentum->momentum_double->E = beam->momentum->momentum_double->pz = 9.000000001;
    beam->properties = make_mc_Properties();

    mc_Vertices_t *vertices = reaction->vertices = make_mc_Vertices(1);
    vertices->mult = 1;
    vertices->in[0].origin = make_mc_Origin();
    vertices->in[0].origin->vz = 65.0f;
    mc_Products_t *products = vertices->in[0].products = make_mc_Products(1);
    products->mult = 1;
    products->in[0].id = 1;
    products->in[0].pdgtype = 211;
    products->in[0].type = PiPlus;
    products->in[0].momentum = make_mc_Momentum();
    products->in[0].momentum->E = 1.0f;
    products->in[0].momentum->px = 0.25f;
    return record;
}

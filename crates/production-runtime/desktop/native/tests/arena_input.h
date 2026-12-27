#ifndef PRODUCER_PARTICIPANT_INPUT_H
#define PRODUCER_PARTICIPANT_INPUT_H
// Normalized intent at a simulation tick. No renderer handles, poses or hit
// claims cross this boundary. Unused channels must be zeroed.
typedef struct {
    float forward, right, yaw, pitch;
    int fire, sprint, reload, jump, reset;
    float orbit, weight;
    int crouch;
} ParticipantInput;
typedef ParticipantInput ArenaInput;
typedef struct {float x,z,hx,hz,height;} ArenaCover;
#endif

// The render record of one decoded picture (see record.c).
#ifndef H2QUEST_RECORD_H
#define H2QUEST_RECORD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define RECORD_BODY_LEN 164

/// A rigid pose in the stream's LOCAL space: metres, unit quaternion x y z w.
struct record_pose {
    float pos[3];
    float quat[4];
};

struct record_eye {
    struct record_pose pose;
    float fov[4]; // tangents' angles, radians: left, right, up, down
};

/// What a picture was drawn from. The app submits the picture with
/// `eye[i].pose` and `eye[i].fov`, and discards one of another epoch.
struct render_record {
    uint8_t mode; // 0 floating screen, 1 immersive
    uint32_t epoch;
    uint64_t frame_id;
    uint64_t pose_id;
    int64_t time_ns; // the pose's XrTime
    struct record_pose head;
    struct record_eye eye[2];
    uint16_t rect[2][4]; // each eye's x, y, w, h in the picture
};

/// Finds the record's SEI NAL in one Annex-B access unit and fills
/// `out`. False when the unit carries none, or one of another version.
bool record_parse(const uint8_t *au, size_t len, struct render_record *out);

#endif

// The little of SVT-AV1 that lib.rs needs, so that its large settings struct
// is only ever read by the C compiler.
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "EbSvtAv1Enc.h"

static void quiet(void *context, SvtAv1LogLevel level, const char *tag, const char *format, va_list args) {
    (void)context;
    if (level > SVT_AV1_LOG_ERROR) return;
    fprintf(stderr, "%s: ", tag ? tag : "SVT-AV1");
    vfprintf(stderr, format, args);
}

// Called once, before the first encoder.
void cs2_av1_hush(void) { svt_av1_set_log_callback(quiet, NULL); }

int32_t cs2_av1_open(EbComponentType **encoder, uint32_t width, uint32_t height, uint32_t fps, int32_t preset, uint32_t quality,
                     uint32_t key_every, uint32_t parallel) {
    EbSvtAv1EncConfiguration config;
    memset(&config, 0, sizeof config);
    EbErrorType error = svt_av1_enc_init_handle(encoder, &config);
    if (error != EB_ErrorNone) return error;
    config.source_width = width;
    config.source_height = height;
    config.frame_rate_numerator = fps;
    config.frame_rate_denominator = 1;
    config.encoder_bit_depth = 8;
    config.encoder_color_format = EB_YUV420;
    config.color_primaries = EB_CICP_CP_BT_709;
    config.transfer_characteristics = EB_CICP_TC_BT_709;
    config.matrix_coefficients = EB_CICP_MC_BT_709;
    config.color_range = EB_CR_STUDIO_RANGE;
    config.enc_mode = (int8_t)preset;
    config.rate_control_mode = SVT_AV1_RC_MODE_CQP_OR_CRF;
    config.qp = quality;
    config.intra_period_length = (int32_t)key_every - 1;
    config.intra_refresh_type = SVT_AV1_KF_REFRESH;
    config.level_of_parallelism = parallel;
    error = svt_av1_enc_set_parameter(*encoder, &config);
    if (error == EB_ErrorNone) error = svt_av1_enc_init(*encoder);
    return error;
}

// A null `y` says that there are no more pictures. It copies the picture.
int32_t cs2_av1_send(EbComponentType *encoder, const uint8_t *y, const uint8_t *u, const uint8_t *v, uint32_t width, uint32_t height,
                     int64_t number) {
    EbBufferHeaderType header;
    EbSvtIOFormat      picture;
    memset(&header, 0, sizeof header);
    memset(&picture, 0, sizeof picture);
    header.size = sizeof header;
    header.pic_type = EB_AV1_INVALID_PICTURE;
    header.pts = number;
    if (y) {
        picture.luma = (uint8_t *)y;
        picture.cb = (uint8_t *)u;
        picture.cr = (uint8_t *)v;
        picture.y_stride = width;
        picture.cb_stride = picture.cr_stride = width / 2;
        header.p_buffer = (uint8_t *)&picture;
        header.n_filled_len = width * height * 3 / 2;
    } else {
        header.flags = EB_BUFFERFLAG_EOS;
    }
    return svt_av1_enc_send_picture(encoder, &header);
}

// 0: a packet, to be released; 1: none for now; 2: the last is out; else an error.
int32_t cs2_av1_receive(EbComponentType *encoder, uint8_t all_sent, EbBufferHeaderType **packet, const uint8_t **data, uint32_t *length,
                        int64_t *number, uint8_t *key) {
    EbErrorType error = svt_av1_enc_get_packet(encoder, packet, all_sent);
    if (error == EB_NoErrorEmptyQueue) return 1;
    if (error != EB_ErrorNone) return error;
    if ((*packet)->flags & EB_BUFFERFLAG_ERROR_MASK) return -1;
    if ((*packet)->flags & EB_BUFFERFLAG_EOS && (*packet)->n_filled_len == 0) {
        svt_av1_enc_release_out_buffer(packet);
        return 2;
    }
    *data = (*packet)->p_buffer;
    *length = (*packet)->n_filled_len;
    *number = (*packet)->pts;
    *key = (*packet)->pic_type == EB_AV1_KEY_PICTURE;
    return 0;
}

void cs2_av1_release(EbBufferHeaderType *packet) { svt_av1_enc_release_out_buffer(&packet); }

void cs2_av1_close(EbComponentType *encoder, uint8_t started) {
    if (started) svt_av1_enc_deinit(encoder);
    svt_av1_enc_deinit_handle(encoder);
}

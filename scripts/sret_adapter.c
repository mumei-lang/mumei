// Controlled memory-class/sret runtime adapter.
// This harness is evidence machinery only: it does not validate the adapter
// machine code, general SysV ABI semantics, or arbitrary callers.

#define _GNU_SOURCE

#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#define CONFIG_PATH "sret_adapter_config.bin"
#define RESULT_PATH "sret_adapter_result.bin"
#define CONFIG_MAGIC "MSRTCFG1"
#define RESULT_MAGIC "MSRTRES1"
#define FORMAT_VERSION 1ULL
#define MAX_INPUTS 6ULL
#define ALIGNMENT_BYTES 8ULL

#define STATUS_SUCCESS 0ULL
#define STATUS_REJECT_BEFORE_CALL 1ULL
#define STATUS_REJECT_OBSERVATION 2ULL
#define STATUS_INTERNAL_ERROR 3ULL

#define EXIT_SUCCESS 0
#define EXIT_REJECT_BEFORE_CALL 2
#define EXIT_REJECT_OBSERVATION 3
#define EXIT_INTERNAL_ERROR 4

extern char sret_target[];
extern uint64_t sret_invoke6(
    void *target,
    void *result_object,
    uint64_t input1,
    uint64_t input2,
    uint64_t input3,
    uint64_t input4,
    uint64_t input5,
    uint64_t input6
);

typedef struct {
    uint64_t version;
    uint64_t leaf_count;
    uint64_t object_size;
    uint64_t allocation_size;
    uint64_t object_offset;
    uint64_t guard_before;
    uint64_t guard_after;
    uint64_t guard_byte;
    uint64_t init_byte;
    uint64_t input_count;
    uint64_t fault;
    uint64_t inputs[MAX_INPUTS];
} AdapterConfig;

typedef struct {
    uint64_t status;
    uint64_t call_executed;
    uint64_t object_base;
    uint64_t returned_pointer;
    uint64_t capture_complete;
    unsigned char *pre_object;
    unsigned char *post_object;
    unsigned char *guard_before_copy;
    unsigned char *guard_after_copy;
} AdapterObservation;

static int read_exact(FILE *file, void *buffer, size_t size) {
    return fread(buffer, 1, size, file) == size;
}

static int read_u64(FILE *file, uint64_t *value) {
    unsigned char bytes[8];
    if (!read_exact(file, bytes, sizeof(bytes))) {
        return 0;
    }
    *value = 0;
    for (size_t index = 0; index < sizeof(bytes); index++) {
        *value |= ((uint64_t)bytes[index]) << (8U * index);
    }
    return 1;
}

static int write_u64(FILE *file, uint64_t value) {
    unsigned char bytes[8];
    for (size_t index = 0; index < sizeof(bytes); index++) {
        bytes[index] = (unsigned char)((value >> (8U * index)) & 0xffU);
    }
    return fwrite(bytes, 1, sizeof(bytes), file) == sizeof(bytes);
}

static int read_config(AdapterConfig *config) {
    unsigned char magic[8];
    FILE *file = fopen(CONFIG_PATH, "rb");
    if (file == NULL) {
        return 0;
    }
    int ok = read_exact(file, magic, sizeof(magic))
        && memcmp(magic, CONFIG_MAGIC, sizeof(magic)) == 0
        && read_u64(file, &config->version)
        && read_u64(file, &config->leaf_count)
        && read_u64(file, &config->object_size)
        && read_u64(file, &config->allocation_size)
        && read_u64(file, &config->object_offset)
        && read_u64(file, &config->guard_before)
        && read_u64(file, &config->guard_after)
        && read_u64(file, &config->guard_byte)
        && read_u64(file, &config->init_byte)
        && read_u64(file, &config->input_count)
        && read_u64(file, &config->fault);
    for (size_t index = 0; ok && index < MAX_INPUTS; index++) {
        ok = read_u64(file, &config->inputs[index]);
    }
    if (ok) {
        int extra = fgetc(file);
        ok = extra == EOF;
    }
    fclose(file);
    return ok;
}

static int config_shape_valid(const AdapterConfig *config) {
    if (config->version != FORMAT_VERSION || config->leaf_count < 4 || config->leaf_count > 16) {
        return 0;
    }
    if (config->object_size != config->leaf_count * 8ULL) {
        return 0;
    }
    if (config->input_count > MAX_INPUTS || config->fault > 6) {
        return 0;
    }
    if (config->guard_before < 8 || config->guard_after < 8
        || config->guard_before % 8 != 0 || config->guard_after % 8 != 0) {
        return 0;
    }
    if (config->guard_byte == 0 || config->guard_byte > 0xff
        || config->init_byte == 0 || config->init_byte > 0xff
        || config->guard_byte == config->init_byte) {
        return 0;
    }
    if (config->object_offset != config->guard_before) {
        return 0;
    }
    if (config->object_size > UINT64_MAX - config->object_offset) {
        return 0;
    }
    const uint64_t object_end = config->object_offset + config->object_size;
    if (object_end > UINT64_MAX - config->guard_after) {
        return 0;
    }
    if (config->allocation_size != object_end + config->guard_after) {
        return 0;
    }
    for (size_t index = config->input_count; index < MAX_INPUTS; index++) {
        if (config->inputs[index] != 0) {
            return 0;
        }
    }
    return 1;
}

static int write_result(const AdapterConfig *config, const AdapterObservation *observation) {
    unsigned char magic[8];
    memcpy(magic, RESULT_MAGIC, sizeof(magic));
    FILE *file = fopen(RESULT_PATH, "wb");
    if (file == NULL) {
        return 0;
    }
    int ok = fwrite(magic, 1, sizeof(magic), file) == sizeof(magic)
        && write_u64(file, FORMAT_VERSION)
        && write_u64(file, observation->status)
        && write_u64(file, observation->call_executed)
        && write_u64(file, observation->object_base)
        && write_u64(file, observation->returned_pointer)
        && write_u64(file, observation->capture_complete)
        && write_u64(file, config->object_size)
        && write_u64(file, config->guard_before)
        && write_u64(file, config->guard_after)
        && write_u64(file, config->object_offset)
        && write_u64(file, config->input_count);
    if (ok) {
        ok = fwrite(observation->pre_object, 1, (size_t)config->object_size, file) == (size_t)config->object_size
            && fwrite(observation->post_object, 1, (size_t)config->object_size, file) == (size_t)config->object_size
            && fwrite(observation->guard_before_copy, 1, (size_t)config->guard_before, file) == (size_t)config->guard_before
            && fwrite(observation->guard_after_copy, 1, (size_t)config->guard_after, file) == (size_t)config->guard_after;
    }
    if (fclose(file) != 0) {
        ok = 0;
    }
    return ok;
}

static int byte_repeated(const unsigned char *bytes, size_t count, unsigned char expected) {
    for (size_t index = 0; index < count; index++) {
        if (bytes[index] != expected) {
            return 0;
        }
    }
    return 1;
}

static int finish_observation(
    const AdapterConfig *config,
    AdapterObservation *observation,
    uint64_t status,
    int exit_code
) {
    observation->status = status;
    if (!write_result(config, observation)) {
        return EXIT_INTERNAL_ERROR;
    }
    return exit_code;
}

int main(void) {
    AdapterConfig config;
    memset(&config, 0, sizeof(config));
    if (!read_config(&config) || !config_shape_valid(&config)) {
        fputs("reject_before_call: invalid controlled adapter configuration\n", stderr);
        return EXIT_REJECT_BEFORE_CALL;
    }
    if (config.fault == 2 || config.fault == 3) {
        fputs("reject_before_call: pre-call fault selector is active\n", stderr);
        return EXIT_REJECT_BEFORE_CALL;
    }

    unsigned char *mapping = mmap(
        NULL,
        (size_t)config.allocation_size,
        PROT_READ | PROT_WRITE,
        MAP_PRIVATE | MAP_ANONYMOUS,
        -1,
        0
    );
    if (mapping == MAP_FAILED) {
        fputs("internal_error: controlled allocation failed\n", stderr);
        return EXIT_INTERNAL_ERROR;
    }

    int exit_code = EXIT_INTERNAL_ERROR;
    unsigned char *pre_object = NULL;
    unsigned char *post_object = NULL;
    unsigned char *guard_before_copy = NULL;
    unsigned char *guard_after_copy = NULL;
    AdapterObservation observation;
    memset(&observation, 0, sizeof(observation));

    unsigned char *object = mapping + config.object_offset;
    if (config.fault == 1) {
        object += 1;
    }
    observation.object_base = (uint64_t)(uintptr_t)object;
    if (((uintptr_t)object % ALIGNMENT_BYTES) != 0) {
        fputs("reject_before_call: result object base is not aligned\n", stderr);
        observation.status = STATUS_REJECT_BEFORE_CALL;
        exit_code = EXIT_REJECT_BEFORE_CALL;
        goto done;
    }

    memset(mapping, (int)config.guard_byte, (size_t)config.guard_before);
    memset(object, (int)config.init_byte, (size_t)config.object_size);
    memset(object + config.object_size, (int)config.guard_byte, (size_t)config.guard_after);

    pre_object = calloc((size_t)config.object_size, 1);
    post_object = calloc((size_t)config.object_size, 1);
    guard_before_copy = calloc((size_t)config.guard_before, 1);
    guard_after_copy = calloc((size_t)config.guard_after, 1);
    if (pre_object == NULL || post_object == NULL || guard_before_copy == NULL || guard_after_copy == NULL) {
        fputs("internal_error: capture allocation failed\n", stderr);
        goto done;
    }
    observation.pre_object = pre_object;
    observation.post_object = post_object;
    observation.guard_before_copy = guard_before_copy;
    observation.guard_after_copy = guard_after_copy;

    memcpy(pre_object, object, (size_t)config.object_size);

    const uint64_t returned = sret_invoke6(
        (void *)sret_target,
        object,
        config.inputs[0],
        config.inputs[1],
        config.inputs[2],
        config.inputs[3],
        config.inputs[4],
        config.inputs[5]
    );
    observation.call_executed = 1;

    uint64_t observed_returned = returned;
    if (config.fault == 5) {
        observed_returned ^= 1ULL;
    }
    observation.returned_pointer = observed_returned;

    if (config.fault == 4) {
        mapping[0] ^= 0xffU;
    }

    if (config.fault != 6) {
        memcpy(post_object, object, (size_t)config.object_size);
        memcpy(guard_before_copy, mapping, (size_t)config.guard_before);
        memcpy(guard_after_copy, object + config.object_size, (size_t)config.guard_after);
        observation.capture_complete = 1;
    }

    const int observation_valid = observation.capture_complete
        && observed_returned == (uint64_t)(uintptr_t)object
        && byte_repeated(guard_before_copy, (size_t)config.guard_before, (unsigned char)config.guard_byte)
        && byte_repeated(guard_after_copy, (size_t)config.guard_after, (unsigned char)config.guard_byte);
    if (!observation_valid) {
        fputs("reject_observation: post-return controlled observation failed\n", stderr);
        exit_code = finish_observation(&config, &observation, STATUS_REJECT_OBSERVATION, EXIT_REJECT_OBSERVATION);
        goto done;
    }

    exit_code = finish_observation(&config, &observation, STATUS_SUCCESS, EXIT_SUCCESS);

done:
    free(pre_object);
    free(post_object);
    free(guard_before_copy);
    free(guard_after_copy);
    munmap(mapping, (size_t)config.allocation_size);
    return exit_code;
}

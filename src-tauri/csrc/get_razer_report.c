#include "razercommon.h"
struct razer_report get_razer_report(unsigned char command_class, unsigned char command_id, unsigned char data_size)
{
    struct razer_report r;
    memset(&r, 0, sizeof r);
    r.command_class = command_class;
    r.command_id.id = command_id;
    r.data_size = data_size;
    return r;
}

/* VMU routes (spec 10): the hook for the vendored savemgr core (H:\DC\tools\vmu-workbench\dc\savemgr, whose
   write API is being made modular).  Until it lands every /api/vmu request answers 501 not_implemented and
   GET /api/info reports "vmu": [].

   How to mount the real thing (the router needs no change):
     - replace this file's mgr_vmu_route with a dispatcher on rq->seg[2..] (slot, "image", "file", name, ...);
     - reads: answer directly (ETag header via rs_header);
     - changes: check If-Match (rq->ifmatch) first, then call mgr_need_approval(rq, rs, "vmu.put_image", prompt, 1)
       and return when it answers 1; the approved replay comes back through mgr_route with rq->approved = 1
       on the worker thread, which is where the write itself runs;
     - VMU I/O does not touch the SD card: take neither g_sd nor the SD session. */
#include "mgr.h"

int mgr_vmu_route(mgr_req_t *rq, mgr_resp_t *rs)
{
    (void)rq;
    rs_err(rs, 501, "not_implemented", "VMU routes are not in this build of netgd-mgr yet");
    return 1;
}

void mgr_vmu_info_json(jw_t *j, const char *key)
{
    jw_arr(j, key);
    jw_end(j);
}

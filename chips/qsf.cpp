// SPDX-License-Identifier: GPL-3.0-only
#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <cstdint>
#include <cstring>
#include <vector>
#include "qsound.inc"
#include "spatial.inc"
using Device=qsound_hle_device;
extern "C" Device* qnew(const uint8_t* mem,size_t len,const uint8_t* dsp) noexcept {
 try {
    Device *p=new Device{};
    try { p->samples.assign(mem,mem+len); } catch(...) { delete p; return nullptr; }
    if(dsp)std::memcpy(p->m_dsp_rom,dsp,8192);
    else spatial(*p);
    p->init_register_map();
    for(int n=0;n<4;n++)p->update_sample();
    return p;
 }catch(...){return nullptr;}
}
extern "C" void qdelete(Device*p){delete p;}
extern "C" void qwrite(Device*p,uint8_t reg,uint16_t val){if(p)p->write_data(reg,val);}
extern "C" void qsample(Device*p,int16_t*lr){
 if(p){p->update_sample();lr[0]=p->m_out[0];lr[1]=p->m_out[1];}
}

// SPDX-License-Identifier: GPL-3.0-only
#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <cstdint>
#include <cstring>
#include <vector>
#include "ymfm/ymfm_opl.h"
#include "qsound.inc"

// Orden de bytes del DSP DL-1425: little endian. Sin volcado, construimos
// panoramas y respuestas aproximadas sin distribuir el programa del DSP.
static qsound_hle_device q{};
#include "spatial.inc"
struct Wave : ymfm::ymfm_interface {
 std::vector<uint8_t> rom,ram;
 ymfm::ymf278b synth;
 Wave():synth(*this){ synth.reset(); }
 uint8_t ymfm_external_read(ymfm::access_class, uint32_t addr) override {
    addr &= 0x3fffff;
    if(addr<rom.size())return rom[addr];
    addr-=rom.size();
    return addr<ram.size()?ram[addr]:0xff;
 }
 void ymfm_external_write(ymfm::access_class, uint32_t addr,uint8_t v) override {
    addr &= 0x3fffff;
    if(addr<rom.size())return;
    addr-=rom.size();
    if(ram.empty())ram.resize(0x400000-rom.size(),0xff);
    if(addr<ram.size())ram[addr]=v;
 }
};
static std::unique_ptr<Wave> opl;

static bool legacy;
extern "C" void advanced_init(int id,const uint8_t *dsp,int old_clock){
 legacy=old_clock;
 if(id==0x60){opl=std::make_unique<Wave>();return;}
 if(dsp)std::memcpy(q.m_dsp_rom,dsp,8192);
 else spatial(q);
 q.init_register_map();
 for(int i=0;i<4;i++)q.update_sample();
}
extern "C" void advanced_block(int kind,unsigned total,unsigned off,const uint8_t*data,unsigned n){
 if(kind!=0x8f && (!opl || total>0x400000))std::_Exit(7);
 auto &mem=kind==0x8f?q.samples:kind==0x84?opl->rom:opl->ram;
 mem.resize(total,kind==0x8f?0:255);
 std::memcpy(mem.data()+off,data,n);
}
extern "C" void advanced_write(int id,int a,int b,int c){
 if(id==0xb4){
    // En los volcados a 4 MHz una reactivación volvía a disparar la nota.
    static uint16_t start[16]{}, pitch[16]{};
    int value=a*256+b;
    if(legacy && c<128){
       int ch=c/8;
       if(c%8==1)start[ch]=value;
       if(c%8==3 || (c%8==2 && !pitch[ch] && value))
          q.write_data(8*ch+1,start[ch]);
       if(c%8==2)pitch[ch]=value;
    }
    q.write_data(c,value);
 }
 else if(opl && a<=2){
    opl->synth.write(a*2,b);
    opl->synth.write(a*2+1,c);
 }
}
extern "C" void advanced_audio(int id,unsigned count,int32_t**out){
 for(unsigned i=0;i<count;i++){
    if(id==0xb4){
       q.update_sample();
       for(int ch=0;ch<2;ch++)out[ch][i]=q.m_out[ch];
    }else{
       ymfm::ymf278b::output_data data{};
       opl->synth.generate(&data);
       for(int ch=0;ch<2;ch++)out[ch][i]=data.data[ch+4];
    }
 }
}

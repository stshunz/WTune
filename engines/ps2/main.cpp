// SPDX-License-Identifier: GPL-3.0-only
#include "Iop_PsfSubSystem.h"
#include "sound/SoundHandler.h"
#include "iop/IopBios.h"
#include "Ps2Const.h"
#include "PtrStream.h"
#include <cstring>
#include <vector>
#include <stdexcept>
#include "AppConfig.h"
fs::path CAppConfig::GetBasePath() const { return "/nonexistent"; }
#include "disk.h"
#include "worker.h"
struct Pcm final : CSoundHandler {
 void Reset() override {}
 void RecycleBuffers() override {}
 bool HasFreeBuffers() override {return true;}
 void Write(int16* p,unsigned int count,unsigned int rate) override {
   if(rate!=44100) _exit(4);
   output(p,2*count);
 }
};
int main() try {
 uint32_t size;
 auto data=input(&size);
 auto machine=std::make_unique<Iop::CPsfSubSystem>(true);
 auto bios=dynamic_cast<CIopBios*>(machine->GetBios());
 if(!bios)return 3;
 bios->Reset(PS2::IOP_BASE_RAM_SIZE,{});
 auto disk=std::make_shared<Disk>();
 for(auto id:{"psf","host0","hefile"})bios->GetIoman()->RegisterDevice(id,disk);
 std::vector<std::pair<uint8_t*,uint32_t>> parts;
 while(size){
  uint32_t n=0;if(size<4)return 2;
  memcpy(&n,data,4);if(n<4||n>size-4||parts.size()>=16)return 2;
  parts.emplace_back(data+4,n);data+=4+n;size-=4+n;
 }
 for(auto it=parts.rbegin();it!=parts.rend();++it){
   disk->load({it->first,it->second});
 }
 const char *entry="psf:/psf2.irx";
 int module=bios->LoadModuleFromPath(entry);
 if(module<0)return 5;
 bios->StartModule(CIopBios::MODULESTARTREQUEST_SOURCE::REMOTE,module,entry,nullptr,0);
 Pcm sink;
 uint32_t zero=0;output(&zero,4);
 while(true)machine->Update(false,&sink);
} catch(const std::exception& e){fprintf(stderr,"%s\n",e.what());return 6;}

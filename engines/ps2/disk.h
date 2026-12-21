// SPDX-License-Identifier: GPL-3.0-only
// Read-only virtual PSF2 filesystem. No mapping to host paths.
#include <map>
#include <string>
#include <algorithm>
#include <zlib.h>
#include "iop/Ioman_Device.h"
using Bytes=std::vector<uint8_t>;
struct Archive {
 const uint8_t* data;
 size_t size;
 const uint8_t *at(size_t off,size_t len) const {
   if(off>size||len>size-off)throw std::runtime_error("PSF2 offset");
   return data+off;
 }
 uint32_t u32(size_t off) const {
   uint32_t value; memcpy(&value,at(off,4),4); return value;
 }
};
// Some small IRX files provide only one executable section and no PT_LOAD.
// Synthesize the missing program descriptor without moving any sections.
static void sectionOnly(Bytes& file){
 if(file.size()<52||memcmp(file.data(),"\177ELF",4)||file[4]!=1||file[5]!=1||
    file[44]||file[45]||file[46]!=40||file[47])return;
 Archive elf{file.data(),file.size()};
 size_t offset=elf.u32(32),count=file[48]+256*file[49];
 if(count!=2||elf.u32(offset+44)!=1||!(elf.u32(offset+48)&4))return;
 uint32_t pos=elf.u32(offset+56),len=elf.u32(offset+60);
 elf.at(pos,len);
 if(!len||len>0x1f0000||elf.u32(24)>=len)return;
 uint32_t ph=file.size(), fields[8]={1,pos,0,0,len,len,7,4};
 memcpy(file.data()+28,&ph,4);file[42]=32;file[43]=0;file[44]=1;
 file.resize(ph+32);memcpy(file.data()+ph,fields,32);
}
struct Disk final : Iop::Ioman::CDevice {
 std::map<std::string,Bytes> files;
 size_t remaining=96u<<20,entries=8192,blocks=262144;
 static std::string key(std::string path){
  for(char& c:path){if(c=='\\')c='/';if(c>='A'&&c<='Z')c+='a'-'A';}
  return path.substr(std::min(path.find_first_not_of('/'),path.size()));
 }
 void load(Archive fs,size_t offset=0,std::string base="",unsigned depth=0){
  size_t count=fs.u32(offset);
  if(count>entries||depth>16)throw std::runtime_error("PSF2 directory");
  entries-=count;
  for(size_t i=0;i<count;i++){
   size_t p=offset+4+i*48;
   auto n=(const char*)fs.at(p,36);
   std::string name=key(base+std::string(n,strnlen(n,36)));
   size_t begin=fs.u32(p+36),size=fs.u32(p+40),block=fs.u32(p+44);
   if(!size&&!block&&begin){load(fs,begin,name+"/",depth+1);continue;}
   if(size>remaining||(!block&&size))throw std::runtime_error("PSF2 size");
   remaining-=size;
   auto& f=files[name];f.resize(size);
   if(!size)continue;
   size_t parts=(size+block-1)/block,where=begin+parts*4;
   if(parts>blocks)throw std::runtime_error("PSF2 blocks");
   blocks-=parts;
   for(size_t j=0;j<parts;j++){
    size_t clen=fs.u32(begin+4*j),pos=block*j;
    uLongf amount=std::min(block,size-pos);
    if(uncompress(f.data()+pos,&amount,fs.at(where,clen),clen)!=Z_OK||amount!=std::min(block,size-pos))
      throw std::runtime_error("PSF2 zlib");
    where+=clen;
   }
   if(name=="psf2.irx")sectionOnly(f);
  }
 }
 Framework::CStream* GetFile(uint32 mode,const char* path) override {
   auto i=files.find(key(path));
   if(mode!=OPEN_FLAG_RDONLY||i==files.end())return nullptr;
   return new Framework::CPtrStream(i->second.data(),i->second.size());
 }
 Iop::Ioman::DirectoryIteratorPtr GetDirectory(const char*) override {return {};}
};

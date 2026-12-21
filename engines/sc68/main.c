#include "../worker.h"
#include <string.h>
#include <sc68/sc68.h>
#include "dial68/dial68.h"
int dial68(void *data,sc68_dial_f cntl){return -1;}

int main(void){
    uint32_t len;
    uint8_t *bytes=input(&len);
    sc68_init_t init={.flags={.no_load_config=1,.no_save_config=1}};
    if(sc68_init(&init))return 2;
    sc68_create_t params={.sampling_rate=44100,.name="wtune"};
    sc68_t *p=sc68_create(&params);
    if(!p||sc68_load_mem(p,bytes,len))return 3;
    int count=sc68_cntl(p,SC68_GET_TRACKS);
    int first=sc68_cntl(p,SC68_GET_DEFTRK)-1;
    if(count<1||count>99)return 4;
    if(first<0||first>=count)first=0;
    if(sc68_play(p,first+1,1)<0)return 5;
    output(&count,4);output(&first,4);
    for(int i=1;i<=count;i++){
        sc68_music_info_t info={0};
        if(sc68_music_info(p,&info,i,NULL))return 5;
        uint32_t samples=(uint64_t)info.trk.time_ms*441/10;
        char tags[256]={0};
        if(info.title)snprintf(tags,128,"%s",info.title);
        if(info.artist)snprintf(tags+128,128,"%s",info.artist);
        output(&samples,4);output(tags,256);
    }
    uint32_t selected;
    if(fread(&selected,4,1,stdin)!=1||selected>=(unsigned)count)return 6;
    if(sc68_play(p,selected+1,1)<0)return 7;
    int16_t block[2048];
    for(;;){
        int n=1024, rc=sc68_process(p,block,&n);
        if(rc==SC68_ERROR||n<0||n>1024){fprintf(stderr,"sc68 %d %d %s\n",rc,n,sc68_error(p));return 8;}
        if(n)output(block,n*4);
        if(rc&(SC68_LOOP|SC68_END))break;
    }
    return 0;
}

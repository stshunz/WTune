#include "mdxmini.h"
static t_mdxmini data;
int wt_mdx_init(void){
    char file[]="song.mdx",path[]=".";
    mdx_set_rate(44100);
    return mdx_open(&data,file,path)==0 && data.channels==2;
}
int wt_mdx_read(short*p){return mdx_calc_sample(&data,p,1024);}

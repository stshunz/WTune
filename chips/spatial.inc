// SPDX-License-Identifier: GPL-3.0-only
static void spatial(qsound_hle_device &q) {
 auto *t=q.m_dsp_rom;
 for(int ch=0;ch<2;ch++) for(int p=0;p<=32;p++) {
    int index=0x110+196*ch+p;
    // Curvas de ganancia ajustadas con impulsos sintéticos a 44,1 kHz.
    // La vía espacial crece al cruzar al altavoz opuesto.
    int pos=ch?32-p:p;
    double x=pos/32.;
    double dry=pos<=16?1.0:pos==32?0:std::pow((32-pos)/16.,1.4)*0.93+0.07;
    static constexpr double wet[]={0,.14,.20,.27,.32,.35,.48,.59,.63,.65,.66,.75,.76,.78,.79,.81,1};
    double amount=(pos%2)?(wet[pos/2]+wet[pos/2+1])/2:wet[pos/2];
    t[index]=int(-16384*dry);
    t[index+98]=int(-16384*amount);
    t[index+48]=int(-16384*(1-x));
 }
 for(int n=-8;n<=7;n++){
    static const int scale[]={58,58,58,58,77,102,128,154,154};
    t[0x9dc+8+n]=scale[std::abs(n)];
 }
 // Filtros de fase y reflexiones tempranas. Segundo modo con vía directa.
 for(int i=0;i<5;i++){
    int end=0xd53+95*i+94;
    t[end-44-i]=-9400;
    t[end-50-i]=4200;
    t[end-62+i]=-1700;
 }
 // Modelo FIR de 72 muestras por oído, cuantizado en pasos de 1/1024.
 // Respuestas medidas con pulsos propios en WTune 1.0, sin datos de juegos.
 static constexpr int16_t response[2][72]={
    {-4,-8,-9,-7,-5,-5,-7,-7,-5,-2,-1,-1,
     -2,-2,1,3,4,4,4,1,-5,-10,-13,-13,
     -14,-15,-13,-8,-8,-9,-1,14,18,2,-4,37,
     115,332,152,80,23,14,27,27,10,-3,-6,-7,
     -16,-25,-24,-14,-3,2,0,-5,-8,-6,-1,4,
     6,6,6,3,-4,-9,-9,-5,-3,-4,-5,-4},
    {0,2,1,-5,-9,-7,-4,-4,-4,1,5,4,
     2,4,5,2,3,11,16,5,-12,-16,-8,-6,
     -12,-11,-1,2,-5,-5,12,20,5,8,83,308,
     168,143,53,0,8,31,30,14,5,4,-3,-14,
     -20,-16,-8,-2,2,4,4,2,2,3,4,4,
     5,7,6,1,-3,-5,-4,-4,-6,-6,-3,-1}
 };
 for(int ch=0;ch<2;ch++){
    auto *filter=t+0xd53+95*(ch+1);
    std::fill_n(filter,95,0);
    for(int k=0;k<72;k++)filter[94-14-k]=16*response[ch][k];
 }
 t[0xf73+43]=t[0xfa4+43]=-16384;
 t[0xf73+44]=t[0xfa4+44]=-5600;
}


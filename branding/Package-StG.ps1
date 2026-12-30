# Windows resource alpha mask in fixed coordinates. Only remove dark exterior bridges.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$source="$PSScriptRoot\StG Logo NOBG.png"
if((Get-FileHash $source).Hash -ne 'E0EABAAA03F7A049E0B7B7810BAD15DDB35587EBEE6E611F117BD4B585E9BEF3'){throw 'Review mask for changed master'}
Add-Type -TypeDefinition @"
using System;
public static class StgMask {
 public static void Apply(byte[] b,int w,bool glow){
  var d=new float[w*w];
  for(int y=0;y<w;y++)for(int x=0;x<w;x++){
   int i=y*w+x;double u=x/1.65-30,v=y/1.65-188;
   double r=Math.Min(Math.Abs(u-302)-1.5,Math.Abs(u-418)-1.5);
   if(u>538 && u<680)r=Math.Min(r,Math.Abs(v-156)-1.5);
   if(v>36 && v<357 && r<.7 && b[i*4]+b[i*4+1]+b[i*4+2]<60)b[4*i+3]=(byte)(b[4*i+3]*Math.Max(0,Math.Min(1,r+.3)));
   d[i]=b[4*i+3]>128?0:10000;
  }
  if(!glow)return;
  for(int s=1;s>=-1;s-=2)for(int j=w+1;j<w*w-w-1;j++){
   int i=s>0?j:w*w-j-1;
   d[i]=Math.Min(d[i],Math.Min(Math.Min(d[i-s],d[i-w*s])+1,Math.Min(d[i-s*w-1],d[i-s*w+1])+1.414f));
  }
  for(int i=0;i<d.Length;i++){
   double a=b[i*4+3]/255.0,g=(1-a)*.96*Math.Exp(-d[i]*d[i]/1450.0);
   if(g<.002)continue;
   for(int k=0;k<3;k++)b[i*4+k]=(byte)((b[i*4+k]*a+(k==0?255:k==1?161:5)*g)/(a+g));
   b[i*4+3]=(byte)(255*(a+g));
  }
 }
}
"@
foreach($glow in $false,$true){
 $b=[Drawing.Bitmap]::new($source)
 $data=$b.LockBits([Drawing.Rectangle]::new(0,0,$b.Width,$b.Height),[Drawing.Imaging.ImageLockMode]::ReadWrite,[Drawing.Imaging.PixelFormat]::Format32bppArgb)
 $buf=[byte[]]::new($data.Stride*$b.Height)
 [Runtime.InteropServices.Marshal]::Copy($data.Scan0,$buf,0,$buf.Length)
 [StgMask]::Apply($buf,$b.Width,$glow)
 [Runtime.InteropServices.Marshal]::Copy($buf,0,$data.Scan0,$buf.Length)
 $b.UnlockBits($data)
 $name=if($glow){'Glow'}else{'Clean'}
 $b.Save("$PSScriptRoot\StG-$name.png",[Drawing.Imaging.ImageFormat]::Png)
 $b.Dispose()
}
& "$PSScriptRoot\Build-StGIcons.ps1"

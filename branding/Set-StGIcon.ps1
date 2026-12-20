# Package the local unsigned dev.5 runtime only. Never edit the rolling installation.
$ErrorActionPreference='Stop'
$root=Split-Path (Split-Path $PSScriptRoot)
$exe="$root\build\dev3\x86_64-pc-windows-msvc\release\vodka.exe"
$icon="$PSScriptRoot\..\launcher\src-tauri\icons\icon.ico"
if((Get-Item -LiteralPath $exe).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Unexpected link'}
$bytes=[IO.File]::ReadAllBytes($exe)
$pe=[BitConverter]::ToInt32($bytes,60)
$id=Get-Content "$root\build\dev5-id.txt"
if([BitConverter]::ToUInt16($bytes,$pe+4) -ne 0x8664 -or [BitConverter]::ToUInt32($bytes,$pe+156) -or [BitConverter]::ToUInt32($bytes,$pe+172) -or ![Text.Encoding]::ASCII.GetString($bytes).Contains("VODKA-BUILD-ID:$id;")){throw 'Expected unbranded, unsigned x64 dev.5 core'}
Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.ComponentModel;
public static class StGIcon {
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
 static extern IntPtr BeginUpdateResource(string file,bool clear);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
 static extern bool UpdateResource(IntPtr h,IntPtr type,IntPtr name,ushort lang,byte[] buf,uint size);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
 static extern bool EndUpdateResource(IntPtr h,bool discard);
 static void Put(IntPtr h,int kind,int id,byte[] data){
  if(!UpdateResource(h,(IntPtr)kind,(IntPtr)id,0,data,(uint)data.Length))throw new Win32Exception();
 }
 public static void Apply(string file,string ico){
  byte[] src=File.ReadAllBytes(ico);
  int n=BitConverter.ToUInt16(src,4);
  if(n!=6 || BitConverter.ToUInt32(src,0)!=65536)throw new InvalidDataException();
  byte[] group=new byte[6+14*n];
  Array.Copy(src,group,6);
  IntPtr h=BeginUpdateResource(file,false);
  if(h==IntPtr.Zero)throw new Win32Exception();
  try{
   for(int i=0;i<n;i++){
    int p=6+16*i,q=6+14*i;
    Array.Copy(src,p,group,q,12);
    group[q+12]=(byte)(i+1);
    byte[] image=new byte[BitConverter.ToInt32(src,p+8)];
    Array.Copy(src,BitConverter.ToInt32(src,p+12),image,0,image.Length);
    Put(h,3,i+1,image);
   }
   Put(h,14,1,group);
  }catch{EndUpdateResource(h,true);throw;}
  if(!EndUpdateResource(h,false))throw new Win32Exception();
 }
}
"@
[StGIcon]::Apply($exe,$icon)
$after=[IO.File]::ReadAllBytes($exe)
if(![BitConverter]::ToUInt32($after,$pe+156)){throw 'Missing Windows icon'}
$first=$pe+24+[BitConverter]::ToUInt16($bytes,$pe+20)
foreach($i in 0..([BitConverter]::ToUInt16($bytes,$pe+6)-1)){
 $p=$first+$i*40
 # Windows inserts .rsrc before .reloc. Compare sections by name.
 $name=[Text.Encoding]::ASCII.GetString($bytes,$p,8)
 $q=$first
 while($q -lt $first+40*[BitConverter]::ToUInt16($after,$pe+6) -and [Text.Encoding]::ASCII.GetString($after,$q,8) -ne $name){$q+=40}
 if([Text.Encoding]::ASCII.GetString($after,$q,8) -ne $name){throw 'Missing section'}
 $sha=[Security.Cryptography.SHA256]::Create()
 try{
  $oldHash=[Convert]::ToBase64String($sha.ComputeHash($bytes,[BitConverter]::ToInt32($bytes,$p+20),[BitConverter]::ToInt32($bytes,$p+16)))
  $newHash=[Convert]::ToBase64String($sha.ComputeHash($after,[BitConverter]::ToInt32($after,$q+20),[BitConverter]::ToInt32($after,$q+16)))
  if($oldHash -ne $newHash){throw 'Changed original PE section'}
  [Text.Encoding]::ASCII.GetString($bytes,$p,8).Trim([char]0)+' unchanged'
 }finally{$sha.Dispose()}
}

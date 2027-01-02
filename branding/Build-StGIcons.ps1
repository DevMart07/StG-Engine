# Windows resource packaging. The original, transparent master remains untouched.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$img=[Drawing.Bitmap]::new("$PSScriptRoot\StG-Small.png")
$dest="$PSScriptRoot\..\launcher\src-tauri\icons"
$sizes=16,24,32,48,64,128,256
$stream=[IO.MemoryStream]::new()
$writer=[IO.BinaryWriter]::new($stream)
try {
 $writer.Write([uint16]0);$writer.Write([uint16]1);$writer.Write([uint16]$sizes.Count)
 $offset=6+16*$sizes.Count
 foreach($size in $sizes){
  $bitmap=[Drawing.Bitmap]::new($size,$size)
  $gfx=[Drawing.Graphics]::FromImage($bitmap)
  $gfx.InterpolationMode=[Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $gfx.PixelOffsetMode=[Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $gfx.DrawImage($img,0,0,$size,$size)
  $gfx.Dispose()
  $buf=[IO.MemoryStream]::new()
  $bitmap.Save($buf,[Drawing.Imaging.ImageFormat]::Png)
  $data=$buf.ToArray()
  if($size -eq 256){[io.file]::WriteAllBytes("$dest\icon.png",$data)}

  $bitmap.Dispose();$buf.Dispose()
  $writer.Write([byte]($size%256));$writer.Write([byte]($size%256));$writer.Write([uint16]0)
  $writer.Write([uint16]1);$writer.Write([uint16]32)
  $writer.Write([uint32]$data.Length);$writer.Write([uint32]$offset)
  $pos=$stream.Position;$stream.Position=$offset;$writer.Write($data);$offset+=$data.Length;$stream.Position=$pos
 }
 [io.file]::WriteAllBytes("$dest\icon.ico",$stream.ToArray())
 # Tight crops make the same lettering legible in the launcher and on the installer header.
 $art=[Drawing.Rectangle]::new(0,0,$img.Width,$img.Height)
 $mark=[Drawing.Bitmap]::new(256,256)
 $g=[Drawing.Graphics]::FromImage($mark)
 try {
   $g.InterpolationMode=[Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
   $g.DrawImage($img,[Drawing.Rectangle]::new(0,0,$mark.Width,$mark.Height),$art,[Drawing.GraphicsUnit]::Pixel)
   $mark.Save("$PSScriptRoot\..\launcher\public\stg-small.png",[Drawing.Imaging.ImageFormat]::Png)
 } finally {$g.Dispose();$mark.Dispose()}

 $header=[Drawing.Bitmap]::new(150,57,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
 $g=[Drawing.Graphics]::FromImage($header)
 try {
   $g.Clear([Drawing.Color]::FromArgb(245,248,255))
   $g.InterpolationMode=[Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
   $g.DrawImage($img,[Drawing.Rectangle]::new(93,3,51,51),$art,[Drawing.GraphicsUnit]::Pixel)
   $header.Save("$PSScriptRoot\StG-Setup-Header.bmp",[Drawing.Imaging.ImageFormat]::Bmp)
 } finally {$g.Dispose();$header.Dispose()}
} finally {$img.Dispose();$writer.Dispose();$stream.Dispose()}

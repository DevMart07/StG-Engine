# Windows resource packaging. The original, transparent master remains untouched.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$img=[Drawing.Bitmap]::new("$PSScriptRoot\StG-Glow.png")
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
  if($size -eq 128){
    [io.file]::WriteAllBytes("$PSScriptRoot\..\launcher\public\stg-small.png",$data)
    $raw=[io.memorystream]::new()
    foreach($y in 0..127){foreach($x in 0..127){$c=$bitmap.GetPixel($x,$y);$raw.WriteByte($c.R);$raw.WriteByte($c.G);$raw.WriteByte($c.B);$raw.WriteByte($c.A)}}
    [io.file]::WriteAllBytes("$PSScriptRoot\..\crates\larp-overlay\assets\stg.rgba",$raw.ToArray());$raw.Dispose()
  }
  $bitmap.Dispose();$buf.Dispose()
  $writer.Write([byte]($size%256));$writer.Write([byte]($size%256));$writer.Write([uint16]0)
  $writer.Write([uint16]1);$writer.Write([uint16]32)
  $writer.Write([uint32]$data.Length);$writer.Write([uint32]$offset)
  $pos=$stream.Position;$stream.Position=$offset;$writer.Write($data);$offset+=$data.Length;$stream.Position=$pos
 }
 [io.file]::WriteAllBytes("$dest\icon.ico",$stream.ToArray())
} finally {$img.Dispose();$writer.Dispose();$stream.Dispose()}

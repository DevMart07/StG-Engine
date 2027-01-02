# Windows resource packaging. The original, transparent master remains untouched.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$img=[Drawing.Bitmap]::new("$PSScriptRoot\StG-Small.png")
$dest="$PSScriptRoot\..\launcher\src-tauri\icons"
$sizes=16,20,24,28,32,36,40,44,48,64,96,128,256
# Ignore the near-transparent fringe when sizing the icon. Keep the whole
# foreground inside the canvas and leave room for antialiasing on both sides.
$bounds=[Drawing.Rectangle]::Empty
for($y=0;$y -lt $img.Height;$y++){
 for($x=0;$x -lt $img.Width;$x++){
  if($img.GetPixel($x,$y).A -lt 16){continue}
  $pixel=[Drawing.Rectangle]::new($x,$y,1,1)
  if($bounds.IsEmpty){$bounds=$pixel}
  else{$bounds=[Drawing.Rectangle]::Union($bounds,$pixel)}
 }
}
if($bounds.IsEmpty){throw 'The icon master contains no visible artwork.'}
$scale=[Math]::Max($bounds.Width,$bounds.Height)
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
  $gfx.CompositingMode=[Drawing.Drawing2D.CompositingMode]::SourceCopy
  $factor=0.98*$size/$scale
  $width=$bounds.Width*$factor
  $height=$bounds.Height*$factor
  $target=[Drawing.RectangleF]::new(($size-$width)/2,($size-$height)/2,$width,$height)
  $gfx.DrawImage($img,$target,[Drawing.RectangleF]$bounds,[Drawing.GraphicsUnit]::Pixel)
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
} finally {$img.Dispose();$writer.Dispose();$stream.Dispose()}

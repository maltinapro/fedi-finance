import { useEffect, useRef, type ImgHTMLAttributes } from 'react'

/**
 * `<img>` for a blob: an `<img>` cannot send the bearer token, so protected images are fetched as blobs and shown via
 * an object URL, which is revoked when the blob changes or the image unmounts.
 */
export function BlobImage({
  blob,
  ...props
}: { blob: Blob } & Omit<ImgHTMLAttributes<HTMLImageElement>, 'src'>) {
  const ref = useRef<HTMLImageElement>(null)
  useEffect(() => {
    const img = ref.current
    const url = URL.createObjectURL(blob)
    if (img) img.src = url
    return () => {
      img?.removeAttribute('src')
      URL.revokeObjectURL(url)
    }
  }, [blob])
  return <img ref={ref} {...props} />
}

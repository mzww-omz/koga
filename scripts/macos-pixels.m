#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
// Sample only the benchmark window. The target is the two-cell marker
// in the bottom row. A missing transition is a timeout, not a zero.
int main(int argc, char **argv) {
  if (argc != 2)
    return 1;
  int pid = atoi(argv[1]);
  CGWindowID w = 0;
  for (NSDictionary *item in CFBridgingRelease(
           CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, 0))) {
    if ([item[@"kCGWindowOwnerPID"] intValue] == pid)
      w = [item[@"kCGWindowNumber"] unsignedIntValue];
  }
  if (!w)
    return 1;
  for (int i = 0; i < 65; i++)
    @autoreleasepool {
      double start = CACurrentMediaTime();
      for (int down = 1; down >= 0; down--) {
        CGEventRef e = CGEventCreateKeyboardEvent(
            NULL, i == 0 ? 102 : (i % 2 ? 9 : 51), down);
        CGEventSetFlags(e, 0);
        CGEventPostToPid(pid, e);
        CFRelease(e);
      }
      if (i == 0) {
        usleep(350000);
        continue;
      }
      int found = 0;
      while (CACurrentMediaTime() - start < .15) {
        CGImageRef im = CGWindowListCreateImage(
            CGRectNull, kCGWindowListOptionIncludingWindow, w,
            kCGWindowImageBoundsIgnoreFraming);
        if (!im)
          return 2;
        size_t width = CGImageGetWidth(im), height = CGImageGetHeight(im);
        if (width != 1632 || height != 1008 || CGImageGetBitsPerPixel(im) != 32)
          return 3;
        CFDataRef data = CGDataProviderCopyData(CGImageGetDataProvider(im));
        if (!data)
          return 4;
        const UInt8 *p = CFDataGetBytePtr(data);
        int lit = 0;
        for (int y = height - 36; y < height - 16; y++)
          for (int x = 42; x < 46; x++)
            if (p[y * CGImageGetBytesPerRow(im) + x * 4 + 1] > 120)
              lit++;
        int body = 0;
        for (int y = 100; y < 200; y++)
          for (int x = 60; x < 420; x++)
            if (p[y * CGImageGetBytesPerRow(im) + x * 4 + 1] > 120)
              body++;
        CFRelease(data);
        CGImageRelease(im);
        if (body < 100)
          return 5;

        if ((lit > 4) == (i % 2)) {
          printf("%d %f %zu %zu\n", i, (CACurrentMediaTime() - start) * 1000,
                 width, height);
          found = 1;
          break;
        }
        usleep(1000);
      }
      if (!found)
        printf("%d missing 1632 1008\n", i);
      usleep(45000);
    }
}

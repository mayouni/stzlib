/* Prints the sizes, offsets and numbers lin.rs writes by hand, from the headers Zig ships; run it on Linux:
   zig cc -target x86_64-linux-musl -static headers_linux.c -o headers_linux */
#include <linux/videodev2.h>
#include <sys/mman.h>
#include <fcntl.h>
#include <poll.h>
#include <errno.h>
#include <time.h>
#include <stdio.h>
#include <stddef.h>
#define V(x) printf(#x " 0x%lx\n",(unsigned long)(x))
#define Z(t) printf("sizeof " #t " %zu\n",sizeof(struct t))
#define O(t,m) printf(#t "." #m " %zu\n",offsetof(struct t,m))
int main(){Z(v4l2_capability);O(v4l2_capability,card);O(v4l2_capability,capabilities);O(v4l2_capability,device_caps);
Z(v4l2_format);O(v4l2_format,fmt.pix.width);O(v4l2_format,fmt.pix.pixelformat);O(v4l2_format,fmt.pix.field);O(v4l2_format,fmt.pix.bytesperline);
Z(v4l2_streamparm);O(v4l2_streamparm,parm.capture.timeperframe);Z(v4l2_requestbuffers);O(v4l2_requestbuffers,memory);
Z(v4l2_buffer);O(v4l2_buffer,bytesused);O(v4l2_buffer,flags);O(v4l2_buffer,timestamp);O(v4l2_buffer,memory);O(v4l2_buffer,m.offset);O(v4l2_buffer,length);
Z(v4l2_queryctrl);O(v4l2_queryctrl,minimum);O(v4l2_queryctrl,maximum);O(v4l2_queryctrl,flags);Z(v4l2_control);O(v4l2_control,value);
V(VIDIOC_QUERYCAP);V(VIDIOC_S_FMT);V(VIDIOC_REQBUFS);V(VIDIOC_QUERYBUF);V(VIDIOC_QBUF);V(VIDIOC_DQBUF);V(VIDIOC_STREAMON);V(VIDIOC_STREAMOFF);V(VIDIOC_S_PARM);V(VIDIOC_G_CTRL);V(VIDIOC_S_CTRL);V(VIDIOC_QUERYCTRL);
V(V4L2_CAP_DEVICE_CAPS);V(V4L2_CAP_VIDEO_CAPTURE);V(V4L2_CAP_STREAMING);V(V4L2_PIX_FMT_YUYV);V(V4L2_PIX_FMT_MJPEG);V(V4L2_BUF_TYPE_VIDEO_CAPTURE);V(V4L2_FIELD_ANY);V(V4L2_MEMORY_MMAP);V(V4L2_BUF_FLAG_ERROR);V(V4L2_BUF_FLAG_TIMESTAMP_MASK);V(V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC);
V(V4L2_CID_EXPOSURE_ABSOLUTE);V(V4L2_CID_EXPOSURE_AUTO);V(V4L2_EXPOSURE_APERTURE_PRIORITY);V(V4L2_EXPOSURE_MANUAL);V(V4L2_CID_GAIN);V(V4L2_CID_AUTOGAIN);V(V4L2_CID_WHITE_BALANCE_TEMPERATURE);V(V4L2_CID_AUTO_WHITE_BALANCE);V(V4L2_CID_FOCUS_ABSOLUTE);V(V4L2_CID_FOCUS_AUTO);V(V4L2_CTRL_FLAG_DISABLED);V(V4L2_CTRL_FLAG_READ_ONLY);
V(O_RDWR);V(O_NONBLOCK);V(PROT_READ|PROT_WRITE);V(MAP_SHARED);V(POLLIN);V(EINTR);V(EACCES);V(EBUSY);V(EAGAIN);V(CLOCK_MONOTONIC);return 0;}

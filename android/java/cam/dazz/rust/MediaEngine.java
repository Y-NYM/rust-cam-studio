package cam.dazz.rust;

import android.Manifest;
import android.content.pm.PackageManager;
import android.graphics.*;
import android.media.MediaRecorder;
import android.opengl.*;
import android.os.*;
import android.view.Surface;
import java.io.*;
import java.nio.*;

/** Camera/EGL/encoder transport. The film shader and its coefficients are supplied by Rust. */
final class MediaEngine {
    private final DazzActivity activity;
    private final HandlerThread thread=new HandlerThread("DazzGPU");
    private Handler handler;
    private final String fragment;
    private float[] film;
    private byte[][] images;
    private byte[][] uploaded=new byte[5][];
    private volatile FilmSettings pendingFilm;
    private static final class FilmSettings {
        final float[] values;final byte[][] images;final float ratio;
        FilmSettings(float[] values,byte[][] images,float ratio){this.values=values.clone();this.images=images.clone();this.ratio=ratio;}
    }
    private final Runnable applyFilm=this::applyFilmSettings;
    private void applyFilmSettings(){
        FilmSettings next=pendingFilm;if(this.closed || next==null)return;
        film=next.values;images=next.images;aspect=Math.max(0.35f,Math.min(2f,next.ratio));
        try{if(this.program!=0){current();uploadTextures();}}catch(Exception ex){activity.error("Film: "+ex.getMessage());}
    }
    private float aspect;
    private volatile int sensorRotation=90, sourceWidth=1280, sourceHeight=960;
    private boolean closed, video;
    private boolean loggedTransform;
    private long lastPreview, lastSensorTimestamp;
    private long previewCostNs;
    private RecordingClock recordingClock;
    private EGLDisplay display;
    private EGLContext context;
    private EGLConfig config;
    private EGLSurface pbuffer, videoSurface;
    private int program, cameraTexture, vbo;
    private int[] textures=new int[5];
    private volatile SurfaceTexture input;
    private Surface cameraSurface;
    private final float[] transform=new float[16];
    private ByteBuffer readback;
    private Surface encoderInput;
    private int position, grade, matrix, outputRatio, sourceRatio, time;
    private static final String[] SAMPLERS={"uCamera","uGrain","uVignette","uLeak","uMask","uFrame"};
    private MediaRecorder recorder;
    private File videoFile, pendingFile;
    private int videoWidth,videoHeight;
    private static final String VERTEX="attribute vec2 aPosition; varying vec2 vUv; void main(){vUv=(aPosition+1.0)*0.5;gl_Position=vec4(aPosition,0.0,1.0);}";

    MediaEngine(DazzActivity activity,String fragment,float[] film,byte[][] images,float aspect){this.activity=activity;this.fragment=fragment;this.film=film.clone();this.images=images.clone();this.aspect=aspect;}
    void start(){thread.start();handler=new Handler(thread.getLooper());handler.post(()->{try{initialize();}catch(Exception ex){activity.error("GPU: "+ex.getMessage());release();}});}
    private void current(){if(!EGL14.eglMakeCurrent(display,pbuffer,pbuffer,context))throw new IllegalStateException("EGL context "+EGL14.eglGetError());}
    private void initialize(){
        display=EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY);int[] version=new int[2];
        if(!EGL14.eglInitialize(display,version,0,version,1))throw new IllegalStateException("EGL initialize");
        int[] attributes={EGL14.EGL_RED_SIZE,8,EGL14.EGL_GREEN_SIZE,8,EGL14.EGL_BLUE_SIZE,8,EGL14.EGL_ALPHA_SIZE,8,EGL14.EGL_RENDERABLE_TYPE,EGL14.EGL_OPENGL_ES2_BIT,EGL14.EGL_SURFACE_TYPE,EGL14.EGL_WINDOW_BIT|EGL14.EGL_PBUFFER_BIT,0x3142,1,EGL14.EGL_NONE};
        EGLConfig[] configs=new EGLConfig[1];int[] count=new int[1];
        if(!EGL14.eglChooseConfig(display,attributes,0,configs,0,1,count,0) || count[0]==0)throw new IllegalStateException("No recordable EGL configuration");
        config=configs[0];context=EGL14.eglCreateContext(display,config,EGL14.EGL_NO_CONTEXT,new int[]{EGL14.EGL_CONTEXT_CLIENT_VERSION,2,EGL14.EGL_NONE},0);
        pbuffer=EGL14.eglCreatePbufferSurface(display,config,new int[]{EGL14.EGL_WIDTH,480,EGL14.EGL_HEIGHT,1200,EGL14.EGL_NONE},0);current();
        program=GLES20.glCreateProgram();int vs=compile(GLES20.GL_VERTEX_SHADER,VERTEX),fs=compile(GLES20.GL_FRAGMENT_SHADER,fragment);
        GLES20.glAttachShader(program,vs);GLES20.glAttachShader(program,fs);GLES20.glLinkProgram(program);int[] status=new int[1];GLES20.glGetProgramiv(program,GLES20.GL_LINK_STATUS,status,0);
        if(status[0]==0)throw new IllegalStateException(GLES20.glGetProgramInfoLog(program));GLES20.glDeleteShader(vs);GLES20.glDeleteShader(fs);
        int[] ids=new int[1];GLES20.glGenTextures(1,ids,0);cameraTexture=ids[0];GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES,cameraTexture);
        GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES,GLES20.GL_TEXTURE_MIN_FILTER,GLES20.GL_LINEAR);GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES,GLES20.GL_TEXTURE_MAG_FILTER,GLES20.GL_LINEAR);
        GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES,GLES20.GL_TEXTURE_WRAP_S,GLES20.GL_CLAMP_TO_EDGE);GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES,GLES20.GL_TEXTURE_WRAP_T,GLES20.GL_CLAMP_TO_EDGE);
        GLES20.glGenTextures(5,textures,0);uploadTextures();
        GLES20.glGenBuffers(1,ids,0);vbo=ids[0];GLES20.glBindBuffer(GLES20.GL_ARRAY_BUFFER,vbo);
        FloatBuffer vertices=ByteBuffer.allocateDirect(24).order(ByteOrder.nativeOrder()).asFloatBuffer();vertices.put(new float[]{-1,-1,3,-1,-1,3}).position(0);GLES20.glBufferData(GLES20.GL_ARRAY_BUFFER,24,vertices,GLES20.GL_STATIC_DRAW);
        // One program, one context. Switching EGL draw surfaces preserves GL state.
        GLES20.glUseProgram(program);
        position=GLES20.glGetAttribLocation(program,"aPosition");
        GLES20.glEnableVertexAttribArray(position);
        GLES20.glVertexAttribPointer(position,2,GLES20.GL_FLOAT,false,8,0);
        grade=GLES20.glGetUniformLocation(program,"uG[0]");
        matrix=GLES20.glGetUniformLocation(program,"uMatrix");
        outputRatio=GLES20.glGetUniformLocation(program,"uAspect");
        sourceRatio=GLES20.glGetUniformLocation(program,"uSourceAspect");
        time=GLES20.glGetUniformLocation(program,"uTime");
        for(int i=0;i<SAMPLERS.length;i++){
            GLES20.glUniform1i(GLES20.glGetUniformLocation(program,SAMPLERS[i]),i);
        }
        input=new SurfaceTexture(cameraTexture);input.setDefaultBufferSize(sourceWidth,sourceHeight);input.setOnFrameAvailableListener(texture->renderFrame(),handler);
        cameraSurface=new Surface(input);activity.surfaceReady(this,cameraSurface);
    }
    private int compile(int type,String source){int shader=GLES20.glCreateShader(type);GLES20.glShaderSource(shader,source);GLES20.glCompileShader(shader);int[] ok=new int[1];GLES20.glGetShaderiv(shader,GLES20.GL_COMPILE_STATUS,ok,0);if(ok[0]==0)throw new IllegalStateException(GLES20.glGetShaderInfoLog(shader));return shader;}
    void setCameraInfo(int width,int height,int rotation,boolean front){
        // Camera2 reads the buffer size when configuring the session.
        SurfaceTexture texture=input;
        if(texture==null)return;
        sourceWidth=width;sourceHeight=height;sensorRotation=rotation;
        texture.setDefaultBufferSize(width,height);
    }
    void setFilm(float[] values,byte[][] images,float ratio){pendingFilm=new FilmSettings(values,images,ratio);handler.removeCallbacks(applyFilm);handler.post(applyFilm);}
    private void uploadTextures(){
        for(int i=0;i<5;i++){
            if(uploaded[i]==images[i] && uploaded[i]!=null)continue;
            GLES20.glActiveTexture(GLES20.GL_TEXTURE1+i);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D,textures[i]);GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D,GLES20.GL_TEXTURE_MIN_FILTER,GLES20.GL_LINEAR);GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D,GLES20.GL_TEXTURE_MAG_FILTER,GLES20.GL_LINEAR);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D,GLES20.GL_TEXTURE_WRAP_S,GLES20.GL_CLAMP_TO_EDGE);GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D,GLES20.GL_TEXTURE_WRAP_T,GLES20.GL_CLAMP_TO_EDGE);
            Bitmap bitmap=null;
            if(images[i]!=null && images[i].length>0){BitmapFactory.Options options=new BitmapFactory.Options();options.inScaled=false;options.inPremultiplied=false;bitmap=BitmapFactory.decodeByteArray(images[i],0,images[i].length,options);}
            if(bitmap==null){bitmap=Bitmap.createBitmap(1,1,Bitmap.Config.ARGB_8888);bitmap.eraseColor(i==0?0xff808080:i==2 || i==4?0:0xffffffff);}
            GLUtils.texImage2D(GLES20.GL_TEXTURE_2D,0,bitmap,0);bitmap.recycle();uploaded[i]=images[i];
        }
        GLES20.glActiveTexture(GLES20.GL_TEXTURE0);
    }
    private void draw(int width,int height,float outputAspect){
        GLES20.glViewport(0,0,width,height);
        GLES20.glUniform4fv(grade,film.length/4,film,0);
        GLES20.glUniformMatrix4fv(matrix,1,false,transform,0);
        // SurfaceTexture supplies the complete producer transform, including reflections.
        GLES20.glUniform1f(outputRatio,outputAspect);
        GLES20.glUniform1f(sourceRatio,sensorRotation%180==0?(float)sourceWidth/sourceHeight:(float)sourceHeight/sourceWidth);
        GLES20.glUniform1f(time,(lastSensorTimestamp%1000000000000L)/1000000000f);
        GLES20.glDrawArrays(GLES20.GL_TRIANGLES,0,3);
    }
    private void renderFrame(){
        if(closed || input==null)return;
        try {
            input.updateTexImage();
            long now=System.nanoTime(), sensor=input.getTimestamp();
            // updateTexImage latches the newest buffer; older queued callbacks may repeat it.
            if(sensor>0 && sensor==lastSensorTimestamp)return;
            lastSensorTimestamp=sensor;
            input.getTransformMatrix(transform);
            if(!loggedTransform){android.util.Log.i("DazzGPU","sensor="+sensorRotation+" matrix="+java.util.Arrays.toString(transform));loggedTransform=true;}
            if(video && videoSurface!=null){
                if(!EGL14.eglMakeCurrent(display,videoSurface,videoSurface,context))throw new IllegalStateException("Video surface");
                try {
                    draw(videoWidth,videoHeight,(float)videoWidth/videoHeight);
                    long pts=recordingClock.presentationTime(sensor,now);
                    if(!EGLExt.eglPresentationTimeANDROID(display,videoSurface,pts)
                            || !EGL14.eglSwapBuffers(display,videoSurface)){
                        throw new IllegalStateException("Encoder EGL error "+EGL14.eglGetError());
                    }
                } finally { current(); }
            }
            // Never throttle the encoder for preview. Back off when synchronous
            // readback is expensive, especially when sharing the GPU with video.
            long budget=Math.max(video?48_000_000L:30_000_000L,
                    Math.min(125_000_000L,previewCostNs*(video?4:2)));
            if(!activity.resumed || activity.engine!=this || now-lastPreview<budget)return;
            lastPreview=now;
            long start=System.nanoTime();
            int width=aspect>=1?480:360,height=Math.max(32,Math.min(1200,(int)(width/aspect)));
            draw(width,height,aspect);
            int bytes=width*height*4;
            if(readback==null || readback.capacity()!=bytes)readback=ByteBuffer.allocateDirect(bytes).order(ByteOrder.nativeOrder());
            readback.clear();
            GLES20.glReadPixels(0,0,width,height,GLES20.GL_RGBA,GLES20.GL_UNSIGNED_BYTE,readback);
            DazzActivity.nativePreview(readback,width,height);
            previewCostNs=(previewCostNs*7+(System.nanoTime()-start))/8;
        }catch(Exception ex){
            if(video)stopVideo();
            activity.error("Render: "+ex.getMessage());
        }
    }
    boolean toggleVideo(){
        return handler.post(()->{
            if(video)stopVideo();
            else if(closed || activity.engine!=this || !activity.resumed)activity.recordingChanged(this,false);
            else startVideo();
        });
    }
    private void startVideo(){
        try {
            current();File dir=new File(activity.getFilesDir(),"dazz-out");if(!dir.isDirectory() && !dir.mkdirs())throw new IOException("Video folder unavailable");
            pendingFile=File.createTempFile("VIDEO_"+System.currentTimeMillis()+"_",".tmp",dir);
            videoFile=new File(dir,pendingFile.getName().replace(".tmp",".mp4"));
            videoWidth=(int)(aspect>=1?720*aspect:720)&~15;
            videoHeight=(int)(aspect>=1?720:720/aspect)&~15;
            recorder=new MediaRecorder();boolean audio=activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO)==PackageManager.PERMISSION_GRANTED;
            recorder.setOnErrorListener((failed,what,extra)->{
                if(failed!=recorder || !video)return;
                activity.error("Video encoder error "+what+" ("+extra+")");
                stopVideo();
            });
            if(audio)recorder.setAudioSource(MediaRecorder.AudioSource.MIC);
            recorder.setVideoSource(MediaRecorder.VideoSource.SURFACE);
            recorder.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4);
            recorder.setOutputFile(pendingFile.getAbsolutePath());
            recorder.setVideoEncoder(MediaRecorder.VideoEncoder.H264);recorder.setVideoSize(videoWidth,videoHeight);recorder.setVideoFrameRate(30);recorder.setVideoEncodingBitRate(6000000);
            if(audio){recorder.setAudioEncoder(MediaRecorder.AudioEncoder.AAC);recorder.setAudioEncodingBitRate(128000);recorder.setAudioSamplingRate(44100);}
            recorder.prepare();
            encoderInput=recorder.getSurface();
            videoSurface=EGL14.eglCreateWindowSurface(display,config,encoderInput,new int[]{EGL14.EGL_NONE},0);
            if(videoSurface==null || videoSurface==EGL14.EGL_NO_SURFACE)throw new IOException("Video EGL surface unavailable");
            recordingClock=new RecordingClock();
            recorder.start();
            video=true;
            activity.recordingChanged(this,true);
        }catch(Exception ex){
            activity.error("Start video: "+ex.getMessage());
            discardRecorder();
            activity.recordingChanged(this,false);
        }
    }
    private void stopVideo(){
        if(!video)return;
        video=false;
        boolean saved=false;
        try {
            recorder.stop();
            if(pendingFile.length()==0)throw new IOException("Recording is empty");
            if(!pendingFile.renameTo(videoFile)){
                // Preserve a completed file even if finalizing its name failed.
                String path=pendingFile.getAbsolutePath();
                pendingFile=null;
                throw new IOException("Recording retained at "+path);
            }
            pendingFile=null;
            saved=true;
        }catch(Exception ex){
            activity.error("Video stop: "+ex.getMessage());
        }finally{
            discardRecorder();
            activity.recordingChanged(this,false);
        }
        if(saved)activity.videoFinished(videoFile);
    }
    private void discardRecorder(){
        if(videoSurface!=null && videoSurface!=EGL14.EGL_NO_SURFACE){EGL14.eglDestroySurface(display,videoSurface);videoSurface=null;}
        if(encoderInput!=null){encoderInput.release();encoderInput=null;}
        if(recorder!=null){
            try{recorder.release();}catch(RuntimeException ex){LogError(ex);}
            recorder=null;
        }
        if(pendingFile!=null && !pendingFile.delete())android.util.Log.w("DazzGPU","Cannot remove incomplete recording");
        pendingFile=null;recordingClock=null;
    }
    void shutdown(){if(handler!=null)handler.post(this::release);}
    private void release(){
        if(closed)return;try{
            stopVideo();
            if(display!=null && pbuffer!=null)current();
            closed=true;if(input!=null)input.release();if(cameraSurface!=null)cameraSurface.release();
            if(program!=0)GLES20.glDeleteProgram(program);GLES20.glDeleteTextures(5,textures,0);if(cameraTexture!=0)GLES20.glDeleteTextures(1,new int[]{cameraTexture},0);if(vbo!=0)GLES20.glDeleteBuffers(1,new int[]{vbo},0);
            if(display!=null){EGL14.eglMakeCurrent(display,EGL14.EGL_NO_SURFACE,EGL14.EGL_NO_SURFACE,EGL14.EGL_NO_CONTEXT);if(pbuffer!=null)EGL14.eglDestroySurface(display,pbuffer);if(context!=null)EGL14.eglDestroyContext(display,context);EGL14.eglReleaseThread();}
            // NativeActivity also owns a context on the default EGL display.
        }catch(Exception ex){LogError(ex);}finally{closed=true;thread.quitSafely();}
    }
    private void LogError(Exception ex){android.util.Log.e("DazzGPU","Release",ex);}
}

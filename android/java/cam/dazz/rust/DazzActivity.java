package cam.dazz.rust;

import android.Manifest;
import android.app.NativeActivity;
import android.content.*;
import android.content.pm.PackageManager;
import android.graphics.*;
import android.hardware.*;
import android.hardware.camera2.*;
import android.hardware.camera2.params.MeteringRectangle;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.*;
import android.net.Uri;
import android.os.*;
import android.provider.MediaStore;
import android.util.*;
import android.view.*;
import java.io.*;
import java.nio.ByteBuffer;
import java.util.*;

/** Android API/lifecycle bridge. UI, film parameters and photo processing live in Rust. */
public final class DazzActivity extends NativeActivity {
    static { System.loadLibrary("dazzcam"); }
    static native void nativePreview(byte[] pixels, int width, int height);
    static native void nativePhoto(byte[] jpeg, boolean front);
    static native void nativePhotoFailed();
    static native void nativeImported(byte[] image);
    static native void nativeError(String message);
    static native void nativeRecording(boolean active);
    static native void nativeVideo(String path, String thumbnail);
    static native void nativeBack();
    private HandlerThread cameraThread;
    private Handler cameraHandler;
    private CameraDevice camera;
    private CameraCaptureSession session;
    private ImageReader jpeg;
    private CameraCharacteristics characteristics;
    private Surface previewSurface;
    volatile MediaEngine engine;
    volatile boolean resumed, editing, front, recording;
    volatile String state = "Camera starting";
    private String shader;
    private boolean filmReady;
    private float[] film = new float[68];
    private byte[][] textures = new byte[5][];
    private float aspect = 0.75f, zoom = 1;
    private float previewSourceAspect = 0.75f;
    private volatile int flash;
    private int captureSequence, flashPhase;
    private volatile int cameraGeneration;
    private volatile Integer lastAeState;
    private View screenFlash;
    private float previousBrightness;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private long lastError;
    private volatile boolean capturePending;
    private AppUpdates updates;
    private SensorManager sensors;
    private Sensor accelerometer;
    private volatile float roll;

    @Override public void onCreate(Bundle bundle) {
        super.onCreate(bundle);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        getWindow().getDecorView().setSystemUiVisibility(5894);
        cameraThread = new HandlerThread("DazzCamera"); cameraThread.start();
        cameraHandler = new Handler(cameraThread.getLooper());
        sensors = (SensorManager)getSystemService(SENSOR_SERVICE);
        if(sensors != null) accelerometer = sensors.getDefaultSensor(Sensor.TYPE_ACCELEROMETER);
        updates=new AppUpdates(this);
        requestCamera();
    }
    private final SensorEventListener levelListener = new SensorEventListener() {
        @Override public void onSensorChanged(SensorEvent event) {
            float x = event.values[0], y = event.values[1];
            // 0 degrees when the phone is upright; positive when tilted right.
            roll = (float)Math.toDegrees(Math.atan2(x, Math.max(0.01f, Math.abs(y))));
            roll = Math.max(-90f, Math.min(90f, roll));
        }
        @Override public void onAccuracyChanged(Sensor sensor, int accuracy) { }
    };
    @Override public void onResume() {
        super.onResume(); resumed=true;
        if(updates!=null)updates.resume();
        if(sensors != null && accelerometer != null) sensors.registerListener(levelListener, accelerometer, SensorManager.SENSOR_DELAY_UI);
        maybeStart();
    }
    @Override public void onPause() {
        resumed=false;
        if(updates!=null)updates.pause();
        if(sensors != null) sensors.unregisterListener(levelListener);
        stopCamera(); super.onPause();
    }
    @Override public void onDestroy() { if(updates!=null)updates.close();stopCamera(); if(cameraThread!=null)cameraThread.quitSafely(); super.onDestroy(); }
    @Override public void onBackPressed() { nativeBack(); }
    public void finishApp() { runOnUiThread(this::finish); }
    public void requestCamera() {
        runOnUiThread(() -> {
            if(checkSelfPermission(Manifest.permission.CAMERA)!=PackageManager.PERMISSION_GRANTED) {
                ArrayList<String> permissions=new ArrayList<>();permissions.add(Manifest.permission.CAMERA);
                permissions.add(Manifest.permission.RECORD_AUDIO);
                if(Build.VERSION.SDK_INT<29)permissions.add(Manifest.permission.WRITE_EXTERNAL_STORAGE);
                requestPermissions(permissions.toArray(new String[0]),10);
            } else maybeStart();
        });
    }
    @Override public void onRequestPermissionsResult(int request,String[] names,int[] grants) {
        super.onRequestPermissionsResult(request,names,grants);
        if(checkSelfPermission(Manifest.permission.CAMERA)==PackageManager.PERMISSION_GRANTED)maybeStart();
        else state="Tap preview to allow camera, or import a photo";
    }
    public void configure(String fragment) { shader=fragment; runOnUiThread(this::maybeStart); }
    public void setFilm(float[] values, byte[][] images, float ratio) {
        if(values.length!=68 || images.length!=5)return;
        final float[] nextFilm=values.clone();final byte[][] changes=images.clone();
        runOnUiThread(()->{film=nextFilm;for(int i=0;i<5;i++)if(changes[i]!=null)textures[i]=changes[i];aspect=ratio;filmReady=true;
            MediaEngine e=engine;if(e!=null)e.setFilm(film,textures,ratio);else maybeStart();});
    }
    public String cameraStatus() { return state; }
    public String dateStamp() { return new java.text.SimpleDateFormat("yyMMdd",Locale.US).format(new Date()); }
    public void setEditing(boolean value) { runOnUiThread(()->{editing=value;if(value)stopCamera();else maybeStart();}); }
    private void maybeStart() {
        if(!resumed || editing || shader==null || !filmReady || engine!=null || cameraHandler==null)return;
        if(checkSelfPermission(Manifest.permission.CAMERA)!=PackageManager.PERMISSION_GRANTED){state="Tap preview to allow camera";return;}
        state="Opening camera";
        engine=new MediaEngine(this,shader,film,textures,aspect);engine.start();
    }
    void surfaceReady(MediaEngine source, Surface surface) { cameraHandler.post(()->{if(source==engine)openCamera(surface);}); }
    void error(String message) {
        state=message;long now=SystemClock.elapsedRealtime();
        Log.e("DazzCamera",message);
        if(now-lastError>1000){lastError=now;nativeError(message);}
    }
    private void photoError(String message){capturePending=false;flashPhase=0;hideScreenFlash();updateRepeating();nativePhotoFailed();error(message);}
    private void showScreenFlash(Runnable capture) {
        runOnUiThread(()->{
            if(!resumed || !capturePending)return;
            previousBrightness=getWindow().getAttributes().screenBrightness;
            WindowManager.LayoutParams attrs=getWindow().getAttributes();attrs.screenBrightness=1f;getWindow().setAttributes(attrs);
            screenFlash=new View(this);screenFlash.setBackgroundColor(Color.WHITE);
            addContentView(screenFlash,new ViewGroup.LayoutParams(-1,-1));
            mainHandler.postDelayed(capture,180);
        });
    }
    private void hideScreenFlash(){runOnUiThread(()->{
        if(screenFlash==null)return;
        if(screenFlash.getParent() instanceof ViewGroup)((ViewGroup)screenFlash.getParent()).removeView(screenFlash);
        screenFlash=null;WindowManager.LayoutParams attrs=getWindow().getAttributes();attrs.screenBrightness=previousBrightness;getWindow().setAttributes(attrs);
    });}
    private void openCamera(Surface surface) {
        if(!resumed || editing)return;
        final int generation=cameraGeneration;
        final boolean photoFront=front;
        try {
            CameraManager manager=(CameraManager)getSystemService(CAMERA_SERVICE);String id=null;
            for(String candidate:manager.getCameraIdList()) {
                CameraCharacteristics c=manager.getCameraCharacteristics(candidate);
                Integer facing=c.get(CameraCharacteristics.LENS_FACING);
                if(facing!=null && facing==(front?CameraCharacteristics.LENS_FACING_FRONT:CameraCharacteristics.LENS_FACING_BACK)){id=candidate;characteristics=c;break;}
            }
            if(id==null){error("Selected camera is unavailable");return;}
            StreamConfigurationMap map=characteristics.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            Size[] sizes=map.getOutputSizes(SurfaceTexture.class);
            Size stream=Arrays.stream(sizes).filter(s->s.getWidth()<=1280 && s.getHeight()<=1280)
                .min(Comparator.comparingDouble(s->Math.abs((double)s.getWidth()/s.getHeight()-4.0/3.0)*10000+Math.abs(s.getWidth()-1280))).orElse(sizes[0]);
            int rotation=characteristics.get(CameraCharacteristics.SENSOR_ORIENTATION);
            previewSourceAspect=rotation%180==0?(float)stream.getWidth()/stream.getHeight():(float)stream.getHeight()/stream.getWidth();
            previewSurface=surface;
            if(engine==null)return;engine.setCameraInfo(stream.getWidth(),stream.getHeight(),rotation,front);
            Size photo=Arrays.stream(map.getOutputSizes(ImageFormat.JPEG)).filter(s->(long)s.getWidth()*s.getHeight()<=12000000L)
                .max(Comparator.comparingLong(s->(long)s.getWidth()*s.getHeight())).orElse(map.getOutputSizes(ImageFormat.JPEG)[0]);
            jpeg=ImageReader.newInstance(photo.getWidth(),photo.getHeight(),ImageFormat.JPEG,2);
            jpeg.setOnImageAvailableListener(reader->{
                try(Image image=reader.acquireLatestImage()) {
                    if(image!=null && generation==cameraGeneration && capturePending){ByteBuffer buffer=image.getPlanes()[0].getBuffer();byte[] bytes=new byte[buffer.remaining()];buffer.get(bytes);capturePending=false;flashPhase=0;hideScreenFlash();nativePhoto(bytes,photoFront);}
                } catch(Exception ex){if(generation==cameraGeneration && capturePending)photoError("Photo read: "+ex.getMessage());}
            },cameraHandler);
            manager.openCamera(id,new CameraDevice.StateCallback(){
                public void onOpened(CameraDevice device) {
                    if(!resumed || editing || generation!=cameraGeneration){device.close();return;}camera=device;
                    try { device.createCaptureSession(Arrays.asList(previewSurface,jpeg.getSurface()),new CameraCaptureSession.StateCallback(){
                        public void onConfigured(CameraCaptureSession configured){if(generation!=cameraGeneration || !resumed || editing){configured.close();return;}session=configured;updateRepeating();state="Camera ready";}
                        public void onConfigureFailed(CameraCaptureSession s){error("Camera session configuration failed");}
                    },cameraHandler); }catch(Exception ex){error("Camera session: "+ex.getMessage());}
                }
                public void onDisconnected(CameraDevice d){d.close();if(generation!=cameraGeneration)return;camera=null;if(resumed)error("Camera disconnected");}
                public void onError(CameraDevice d,int code){d.close();if(generation!=cameraGeneration)return;camera=null;if(resumed)error("Camera error "+code);}
            },cameraHandler);
        }catch(Exception ex){error("Open camera: "+ex.getMessage());}
    }
    private void controls(CaptureRequest.Builder b,boolean still) {
        b.set(CaptureRequest.CONTROL_MODE,CaptureRequest.CONTROL_MODE_AUTO);
        int[] focusModes=characteristics==null?null:characteristics.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES);
        b.set(CaptureRequest.CONTROL_AF_MODE,contains(focusModes,CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)?CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE:contains(focusModes,CaptureRequest.CONTROL_AF_MODE_AUTO)?CaptureRequest.CONTROL_AF_MODE_AUTO:CaptureRequest.CONTROL_AF_MODE_OFF);
        boolean hasFlash=characteristics!=null && Boolean.TRUE.equals(characteristics.get(CameraCharacteristics.FLASH_INFO_AVAILABLE));
        int[] aeModes=characteristics==null?null:characteristics.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_MODES);
        int ae=CaptureRequest.CONTROL_AE_MODE_ON;
        if(hasFlash && !recording){
            int wanted=flash==2?CaptureRequest.CONTROL_AE_MODE_ON_AUTO_FLASH:flash==1?CaptureRequest.CONTROL_AE_MODE_ON_ALWAYS_FLASH:CaptureRequest.CONTROL_AE_MODE_ON;
            if(contains(aeModes,wanted))ae=wanted;
        }
        b.set(CaptureRequest.CONTROL_AE_MODE,ae);
        b.set(CaptureRequest.FLASH_MODE,hasFlash && recording && flash==1?CaptureRequest.FLASH_MODE_TORCH:
            hasFlash && still && flash==1 && ae==CaptureRequest.CONTROL_AE_MODE_ON?CaptureRequest.FLASH_MODE_SINGLE:CaptureRequest.FLASH_MODE_OFF);
        if(characteristics!=null){
            Rect active=characteristics.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE);
            Float maximum=characteristics.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM);
            float z=Math.max(1,Math.min(zoom,maximum==null?1:maximum));
            if(active!=null){int dx=(int)(active.width()*(1-1/z)/2),dy=(int)(active.height()*(1-1/z)/2);b.set(CaptureRequest.SCALER_CROP_REGION,new Rect(active.left+dx,active.top+dy,active.right-dx,active.bottom-dy));}
        }
    }
    private static boolean contains(int[] values,int wanted){if(values!=null)for(int value:values)if(value==wanted)return true;return false;}
    public float maxZoom(){Float max=characteristics==null?null:characteristics.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM);return max==null?1:max;}
    void updateRepeating() {
        if(camera==null || session==null || previewSurface==null)return;
        try {CaptureRequest.Builder b=camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);b.addTarget(previewSurface);controls(b,false);session.setRepeatingRequest(b.build(),exposureCallback,cameraHandler);}
        catch(Exception ex){if(resumed)error("Camera preview: "+ex.getMessage());}
    }
    private final CameraCaptureSession.CaptureCallback exposureCallback=new CameraCaptureSession.CaptureCallback(){
        @Override public void onCaptureCompleted(CameraCaptureSession active,CaptureRequest request,TotalCaptureResult result){
            if(active!=session)return;
            lastAeState=result.get(CaptureResult.CONTROL_AE_STATE);
            if(!capturePending || flashPhase!=2)return;
            Integer ae=lastAeState;
            if(ae==null || ae==CaptureResult.CONTROL_AE_STATE_CONVERGED || ae==CaptureResult.CONTROL_AE_STATE_FLASH_REQUIRED || ae==CaptureResult.CONTROL_AE_STATE_LOCKED)captureStill(captureSequence);
        }
    };
    public void setFlash(int value){flash=Math.max(0,Math.min(2,value));cameraHandler.post(this::updateRepeating);}
    public void setZoom(float value){zoom=value;cameraHandler.post(this::updateRepeating);}
    public void focus(){cameraHandler.post(()->{
        if(camera==null || session==null)return;
        if(!contains(characteristics.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES),CaptureRequest.CONTROL_AF_MODE_AUTO))return;
        try {CaptureRequest.Builder b=camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);b.addTarget(previewSurface);controls(b,false);b.set(CaptureRequest.CONTROL_AF_MODE,CaptureRequest.CONTROL_AF_MODE_AUTO);b.set(CaptureRequest.CONTROL_AF_TRIGGER,CaptureRequest.CONTROL_AF_TRIGGER_START);session.capture(b.build(),null,cameraHandler);cameraHandler.postDelayed(this::updateRepeating,1800);}
        catch(Exception ex){error("Focus: "+ex.getMessage());}
    });}
    /** Tap-to-focus at display-normalised coordinates (0..1, top-left). */
    public void focusAt(float u, float v) {
        cameraHandler.post(()->{
            if(camera==null || session==null || characteristics==null)return;
            try {
                int rotation=characteristics.get(CameraCharacteristics.SENSOR_ORIENTATION);
                // Undo the preview's aspect crop and display mirror before rotation.
                float pu=Math.max(0f,Math.min(1f,u)), pv=Math.max(0f,Math.min(1f,v));
                if(aspect>previewSourceAspect) pv=(pv-0.5f)*previewSourceAspect/aspect+0.5f;
                else pu=(pu-0.5f)*aspect/previewSourceAspect+0.5f;
                if(front)pu=1f-pu;
                float sx=pu, sy=pv;
                switch(((rotation%360)+360)%360){
                    case 90: sx=pv; sy=1f-pu; break;
                    case 180: sx=1f-pu; sy=1f-pv; break;
                    case 270: sx=1f-pv; sy=pu; break;
                    default: break;
                }
                Rect active=characteristics.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE);
                if(active==null)return;
                float z=Math.max(1f,Math.min(zoom,maxZoom()));
                int cw=Math.max(1,(int)(active.width()/z)),ch=Math.max(1,(int)(active.height()/z));
                int size=Math.max(1,Math.min(cw,ch)/8);
                int cx=Math.round(sx*cw),cy=Math.round(sy*ch);
                int left=active.left+(active.width()-cw)/2+Math.max(0,Math.min(cw-size,cx-size/2));
                int top=active.top+(active.height()-ch)/2+Math.max(0,Math.min(ch-size,cy-size/2));
                MeteringRectangle area=new MeteringRectangle(left,top,size,size,MeteringRectangle.METERING_WEIGHT_MAX);
                CaptureRequest.Builder b=camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                b.addTarget(previewSurface);controls(b,false);
                Integer afRegions=characteristics.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AF);
                Integer aeRegions=characteristics.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AE);
                if(afRegions!=null&&afRegions>0)b.set(CaptureRequest.CONTROL_AF_REGIONS,new MeteringRectangle[]{area});
                if(aeRegions!=null&&aeRegions>0)b.set(CaptureRequest.CONTROL_AE_REGIONS,new MeteringRectangle[]{area});
                if(contains(characteristics.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES),CaptureRequest.CONTROL_AF_MODE_AUTO)){
                    b.set(CaptureRequest.CONTROL_AF_MODE,CaptureRequest.CONTROL_AF_MODE_AUTO);
                    b.set(CaptureRequest.CONTROL_AF_TRIGGER,CaptureRequest.CONTROL_AF_TRIGGER_START);
                }
                b.set(CaptureRequest.CONTROL_AE_PRECAPTURE_TRIGGER,CaptureRequest.CONTROL_AE_PRECAPTURE_TRIGGER_START);
                session.capture(b.build(),null,cameraHandler);
                cameraHandler.postDelayed(this::updateRepeating,1800);
            } catch(Exception ex){error("Focus: "+ex.getMessage());}
        });
    }
    public float levelRoll(){return roll;}
    /**
     * 35 mm-equivalent focal length of the active camera and its zoom range.
     * The ultra-wide value is not invented: min zoom is 1x because this build
     * only opens the main camera of the selected facing.
     */
    public float[] lensInfo(){
        if(characteristics==null)return null;
        float base=26f;
        try {
            float[] focal=characteristics.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS);
            SizeF physical=characteristics.get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE);
            if(focal!=null && focal.length>0 && physical!=null){
                double diagonal=Math.hypot(physical.getWidth(),physical.getHeight());
                if(diagonal>0.1) base=(float)(focal[0]/diagonal*43.266);
            }
        } catch(Exception ignored) { }
        if(base<5f || base>300f) base=26f;
        return new float[]{base,1f,Math.max(1f,maxZoom())};
    }
    public boolean flipCamera(){
        if(recording || capturePending)return false;
        final boolean next=!front;
        try {
            CameraManager manager=(CameraManager)getSystemService(CAMERA_SERVICE);boolean found=false;
            for(String id:manager.getCameraIdList()){
                Integer facing=manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
                if(facing!=null && facing==(next?CameraCharacteristics.LENS_FACING_FRONT:CameraCharacteristics.LENS_FACING_BACK)){found=true;break;}
            }
            if(!found){error(next?"Front camera is unavailable":"Back camera is unavailable");return false;}
        }catch(CameraAccessException ex){error("Switch camera: "+ex.getMessage());return false;}
        runOnUiThread(()->{if(recording || capturePending)return;front=next;zoom=1;stopCamera();maybeStart();});return true;
    }
    public boolean takePhoto(){
        if(camera==null || session==null || jpeg==null || capturePending){error("Camera is not ready");return false;}
        capturePending=true;
        cameraHandler.post(()->{
            final int sequence=++captureSequence;
            cameraHandler.postDelayed(()->{if(sequence==captureSequence && capturePending)photoError("Photo timed out - try again");},8000);
            boolean hardware=characteristics!=null && Boolean.TRUE.equals(characteristics.get(CameraCharacteristics.FLASH_INFO_AVAILABLE));
            if(!hardware && (flash==1 || flash==2 && Integer.valueOf(CaptureResult.CONTROL_AE_STATE_FLASH_REQUIRED).equals(lastAeState))){
                showScreenFlash(()->cameraHandler.post(()->captureStill(sequence)));return;
            }
            if(hardware && flash!=0 && !recording){
                try {
                    flashPhase=1;
                    CaptureRequest.Builder meter=camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                    meter.addTarget(previewSurface);controls(meter,false);
                    meter.set(CaptureRequest.CONTROL_AE_PRECAPTURE_TRIGGER,CaptureRequest.CONTROL_AE_PRECAPTURE_TRIGGER_START);
                    session.capture(meter.build(),new CameraCaptureSession.CaptureCallback(){
                        @Override public void onCaptureCompleted(CameraCaptureSession active,CaptureRequest request,TotalCaptureResult result){
                            if(sequence!=captureSequence || !capturePending || active!=session || flashPhase!=1)return;
                            flashPhase=2;updateRepeating();
                        }
                        @Override public void onCaptureFailed(CameraCaptureSession active,CaptureRequest request,CaptureFailure failure){captureStill(sequence);}
                    },cameraHandler);
                    cameraHandler.postDelayed(()->{if(flashPhase!=0)captureStill(sequence);},2500);
                }catch(Exception ex){photoError("Flash metering: "+ex.getMessage());}
            }else captureStill(sequence);
        });return true;
    }
    private void captureStill(int sequence){
        if(sequence!=captureSequence || !capturePending || camera==null || session==null || jpeg==null || flashPhase==3)return;
        flashPhase=3;
        try {
            CaptureRequest.Builder b=camera.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
            b.addTarget(jpeg.getSurface());controls(b,true);
            b.set(CaptureRequest.JPEG_ORIENTATION,characteristics.get(CameraCharacteristics.SENSOR_ORIENTATION));b.set(CaptureRequest.JPEG_QUALITY,(byte)95);
            session.stopRepeating();
            session.capture(b.build(),new CameraCaptureSession.CaptureCallback(){
                @Override public void onCaptureCompleted(CameraCaptureSession active,CaptureRequest request,TotalCaptureResult result){if(sequence==captureSequence && active==session)updateRepeating();}
                @Override public void onCaptureFailed(CameraCaptureSession active,CaptureRequest request,CaptureFailure failure){if(sequence==captureSequence)photoError("Photo capture failed");}
            },cameraHandler);
        }catch(Exception ex){photoError("Take photo: "+ex.getMessage());}
    }
    public boolean toggleVideo(){MediaEngine e=engine;if(e==null || camera==null){error("Camera is not ready");return false;}e.toggleVideo();return true;}
    void recordingChanged(boolean value){recording=value;nativeRecording(value);cameraHandler.post(this::updateRepeating);}
    private void stopCamera(){
        cameraGeneration++;hideScreenFlash();
        if(capturePending){capturePending=false;nativePhotoFailed();}
        MediaEngine old=engine;engine=null;
        if(cameraHandler!=null)cameraHandler.post(()->{
            captureSequence++;flashPhase=0;
            if(session!=null){session.close();session=null;}if(camera!=null){camera.close();camera=null;}if(jpeg!=null){jpeg.close();jpeg=null;}
            if(old!=null)old.shutdown();
        });
    }
    public void importPhoto(){runOnUiThread(()->{
        Intent intent=new Intent(Intent.ACTION_OPEN_DOCUMENT);intent.setType("image/*");intent.addCategory(Intent.CATEGORY_OPENABLE);startActivityForResult(intent,20);
    });}
    @Override public void onActivityResult(int request,int result,Intent data){
        super.onActivityResult(request,result,data);if(request!=20 || result!=RESULT_OK || data==null)return;
        Uri uri=data.getData();new Thread(()->{
            try(InputStream in=getContentResolver().openInputStream(uri);ByteArrayOutputStream out=new ByteArrayOutputStream()) {
                String mime=getContentResolver().getType(uri);
                if(Build.VERSION.SDK_INT>=28 && mime!=null && !mime.equals("image/jpeg") && !mime.equals("image/png")){
                    Bitmap bitmap=ImageDecoder.decodeBitmap(ImageDecoder.createSource(getContentResolver(),uri),(decoder,info,source)->{
                        decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);int w=info.getSize().getWidth(),h=info.getSize().getHeight();float scale=Math.min(1,4096f/Math.max(w,h));decoder.setTargetSize(Math.max(1,(int)(w*scale)),Math.max(1,(int)(h*scale)));
                    });bitmap.compress(Bitmap.CompressFormat.JPEG,95,out);bitmap.recycle();
                }else {byte[] buffer=new byte[65536];int n;while((n=in.read(buffer))!=-1){if(out.size()+n>64*1024*1024)throw new IOException("Photo is too large");out.write(buffer,0,n);}}
                nativeImported(out.toByteArray());
            }catch(Exception ex){error("Import: "+ex.getMessage());}
        },"DazzImport").start();
    }
    public String savePhoto(byte[] bytes,String name) throws IOException {return publish(bytes,null,name,"image/jpeg").toString();}
    Uri publish(byte[] bytes,File file,String name,String mime) throws IOException {
        ContentValues values=new ContentValues();values.put(MediaStore.MediaColumns.DISPLAY_NAME,name);values.put(MediaStore.MediaColumns.MIME_TYPE,mime);
        boolean video=mime.startsWith("video/");Uri collection=video?MediaStore.Video.Media.EXTERNAL_CONTENT_URI:MediaStore.Images.Media.EXTERNAL_CONTENT_URI;
        if(Build.VERSION.SDK_INT>=29){values.put(MediaStore.MediaColumns.RELATIVE_PATH,video?"Movies/Dazz Rust":"Pictures/Dazz Rust");values.put(MediaStore.MediaColumns.IS_PENDING,1);}
        Uri uri=getContentResolver().insert(collection,values);if(uri==null)throw new IOException("Could not create gallery item");
        try(OutputStream out=getContentResolver().openOutputStream(uri)){
            if(out==null)throw new IOException("Could not open gallery output");
            if(bytes!=null)out.write(bytes);else try(InputStream in=new FileInputStream(file)){byte[] buffer=new byte[65536];int n;while((n=in.read(buffer))!=-1)out.write(buffer,0,n);}
        }catch(Exception ex){getContentResolver().delete(uri,null,null);throw new IOException("Gallery write failed",ex);}
        if(Build.VERSION.SDK_INT>=29){
            ContentValues done=new ContentValues();done.put(MediaStore.MediaColumns.IS_PENDING,0);
            if(getContentResolver().update(uri,done,null,null)!=1){getContentResolver().delete(uri,null,null);throw new IOException("Gallery publication failed");}
        }
        return uri;
    }
    void videoFinished(File file){
        new Thread(()->{
            try {
                publish(null,file,file.getName(),"video/mp4");File thumbnail=new File(file.getParentFile(),file.getName().replace(".mp4",".jpg"));
                MediaMetadataRetriever retriever=new MediaMetadataRetriever();try{
                    retriever.setDataSource(file.getAbsolutePath());Bitmap bitmap=retriever.getFrameAtTime(0);
                    if(bitmap!=null){try(OutputStream out=new FileOutputStream(thumbnail)){bitmap.compress(Bitmap.CompressFormat.JPEG,88,out);}bitmap.recycle();}
                }finally{retriever.release();}
                nativeVideo(file.getAbsolutePath(),thumbnail.getAbsolutePath());
            }catch(Exception ex){error("Video saved privately: "+ex.getMessage());nativeVideo(file.getAbsolutePath(),"");}
        },"DazzVideoSave").start();
    }
    public void shareFile(String path,boolean play){runOnUiThread(()->{
        File file=new File(path);Uri uri=new Uri.Builder().scheme("content").authority("cam.dazz.rust.files").appendPath(file.getName()).build();
        String mime=file.getName().endsWith(".mp4")?"video/mp4":"image/jpeg";
        Intent intent=new Intent(play?Intent.ACTION_VIEW:Intent.ACTION_SEND);intent.setFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if(play)intent.setDataAndType(uri,mime);else {intent.setType(mime);intent.putExtra(Intent.EXTRA_STREAM,uri);intent.setClipData(ClipData.newRawUri("Dazz",uri));}
        try{startActivity(play?intent:Intent.createChooser(intent,"Share"));}catch(Exception ex){error("No application can open this file");}
    });}
}

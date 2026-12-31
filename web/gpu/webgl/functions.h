// SPDX-License-Identifier: GPL-2.0-or-later
// The public functions of EGL 1.4 and OpenGL ES 2.0 that front.c passes on unchanged. Names only,
// from Khronos' egl.h and gl2.h. What front.c answers itself is not in the list.
#pragma once
#define EGL_FUNCTIONS(F) \
    F(eglBindAPI) F(eglBindTexImage) F(eglChooseConfig) F(eglCopyBuffers) F(eglCreateContext) \
    F(eglCreatePbufferFromClientBuffer) F(eglCreatePbufferSurface) F(eglCreatePixmapSurface) \
    F(eglCreateWindowSurface) F(eglDestroyContext) F(eglDestroySurface) F(eglGetConfigAttrib) \
    F(eglGetConfigs) F(eglGetCurrentContext) F(eglGetCurrentDisplay) F(eglGetCurrentSurface) \
    F(eglGetDisplay) F(eglGetError) F(eglInitialize) F(eglMakeCurrent) F(eglQueryAPI) \
    F(eglQueryContext) F(eglQuerySurface) F(eglReleaseTexImage) F(eglReleaseThread) \
    F(eglSurfaceAttrib) F(eglSwapBuffers) F(eglSwapInterval) F(eglTerminate) F(eglWaitClient) \
    F(eglWaitGL) F(eglWaitNative)
#define GL_FUNCTIONS(F) \
    F(glActiveTexture) F(glAttachShader) F(glBindAttribLocation) F(glBindBuffer) \
    F(glBindFramebuffer) F(glBindRenderbuffer) F(glBindTexture) F(glBlendColor) \
    F(glBlendEquation) F(glBlendEquationSeparate) F(glBlendFunc) F(glBlendFuncSeparate) \
    F(glBufferData) F(glBufferSubData) F(glCheckFramebufferStatus) F(glClear) F(glClearColor) \
    F(glClearDepthf) F(glClearStencil) F(glColorMask) F(glCompileShader) \
    F(glCompressedTexImage2D) F(glCompressedTexSubImage2D) F(glCopyTexImage2D) \
    F(glCopyTexSubImage2D) F(glCreateProgram) F(glCreateShader) F(glCullFace) \
    F(glDeleteBuffers) F(glDeleteFramebuffers) F(glDeleteProgram) F(glDeleteRenderbuffers) \
    F(glDeleteShader) F(glDeleteTextures) F(glDepthFunc) F(glDepthMask) F(glDepthRangef) \
    F(glDetachShader) F(glDisable) F(glDisableVertexAttribArray) F(glDrawArrays) \
    F(glDrawElements) F(glEnable) F(glEnableVertexAttribArray) F(glFinish) F(glFlush) \
    F(glFramebufferRenderbuffer) F(glFramebufferTexture2D) F(glFrontFace) F(glGenBuffers) \
    F(glGenerateMipmap) F(glGenFramebuffers) F(glGenRenderbuffers) F(glGenTextures) \
    F(glGetActiveAttrib) F(glGetActiveUniform) F(glGetAttachedShaders) F(glGetAttribLocation) \
    F(glGetBooleanv) F(glGetBufferParameteriv) F(glGetError) F(glGetFloatv) \
    F(glGetFramebufferAttachmentParameteriv) F(glGetIntegerv) F(glGetProgramInfoLog) \
    F(glGetProgramiv) F(glGetRenderbufferParameteriv) F(glGetShaderInfoLog) F(glGetShaderiv) \
    F(glGetShaderPrecisionFormat) F(glGetShaderSource) F(glGetString) F(glGetTexParameterfv) \
    F(glGetTexParameteriv) F(glGetUniformfv) F(glGetUniformiv) F(glGetUniformLocation) \
    F(glGetVertexAttribfv) F(glGetVertexAttribiv) F(glGetVertexAttribPointerv) F(glHint) \
    F(glIsBuffer) F(glIsEnabled) F(glIsFramebuffer) F(glIsProgram) F(glIsRenderbuffer) \
    F(glIsShader) F(glIsTexture) F(glLineWidth) F(glLinkProgram) F(glPixelStorei) \
    F(glPolygonOffset) F(glReadPixels) F(glReleaseShaderCompiler) F(glRenderbufferStorage) \
    F(glSampleCoverage) F(glScissor) F(glShaderBinary) F(glShaderSource) F(glStencilFunc) \
    F(glStencilFuncSeparate) F(glStencilMask) F(glStencilMaskSeparate) F(glStencilOp) \
    F(glStencilOpSeparate) F(glTexImage2D) F(glTexParameterf) F(glTexParameterfv) \
    F(glTexParameteri) F(glTexParameteriv) F(glTexSubImage2D) F(glUniform1f) F(glUniform1fv) \
    F(glUniform1i) F(glUniform1iv) F(glUniform2f) F(glUniform2fv) F(glUniform2i) \
    F(glUniform2iv) F(glUniform3f) F(glUniform3fv) F(glUniform3i) F(glUniform3iv) \
    F(glUniform4f) F(glUniform4fv) F(glUniform4i) F(glUniform4iv) F(glUniformMatrix2fv) \
    F(glUniformMatrix3fv) F(glUniformMatrix4fv) F(glUseProgram) F(glValidateProgram) \
    F(glVertexAttrib1f) F(glVertexAttrib1fv) F(glVertexAttrib2f) F(glVertexAttrib2fv) \
    F(glVertexAttrib3f) F(glVertexAttrib3fv) F(glVertexAttrib4f) F(glVertexAttrib4fv) \
    F(glVertexAttribPointer) F(glViewport)
